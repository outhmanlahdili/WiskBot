//! 0-DH web search (DuckDuckGo HTML default + optional Tavily free-tier BYOK) and
//! SSRF-guarded web page fetching with lightweight HTML-to-Markdown extraction.

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::{redirect::Policy, Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::error::CoreError;
pub use crate::web_proxy::is_non_public_ip;

const WEB_TIMEOUT_SECS: u64 = 15;
const MAX_FETCH_BYTES: usize = 1_500_000; // 1.5 MiB
const DEFAULT_FETCH_MAX_CHARS: usize = 12_000;
const HARD_FETCH_MAX_CHARS: usize = 32_000;
const DEFAULT_SEARCH_RESULTS: usize = 5;
const MAX_SEARCH_RESULTS: usize = 10;
const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

static WEB_CLIENT: OnceLock<Client> = OnceLock::new();

struct PublicOnlyDnsResolver;

impl reqwest::dns::Resolve for PublicOnlyDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
                .collect();
            if addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!("Could not resolve host '{host}'"),
                )) as Box<dyn std::error::Error + Send + Sync>);
            }
            for addr in &addrs {
                if is_non_public_ip(addr.ip()) {
                    return Err(Box::new(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        format!("Host '{host}' resolved to non-public IP {}", addr.ip()),
                    )) as Box<dyn std::error::Error + Send + Sync>);
                }
            }
            let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

fn verify_dns_public_blocking(url: &Url) -> Result<(), CoreError> {
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    let port = url.port_or_known_default().unwrap_or(80);
    let addrs: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|e| CoreError::Validation(format!("Could not resolve host '{host}': {e}")))?
        .collect();
    if addrs.is_empty() {
        return Err(CoreError::Validation(format!(
            "Could not resolve host '{host}'"
        )));
    }
    for addr in addrs {
        if is_non_public_ip(addr.ip()) {
            return Err(CoreError::Validation(format!(
                "Host '{host}' resolved to non-public IP {}",
                addr.ip()
            )));
        }
    }
    Ok(())
}

fn web_http_client() -> Result<&'static Client, CoreError> {
    if let Some(c) = WEB_CLIENT.get() {
        return Ok(c);
    }
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(WEB_TIMEOUT_SECS))
        .user_agent(USER_AGENT)
        .no_proxy()
        .dns_resolver(Arc::new(PublicOnlyDnsResolver))
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.stop();
            }
            match validate_public_web_url(attempt.url().as_str()) {
                Ok(ref next_url) => {
                    if let Err(err) = verify_dns_public_blocking(next_url) {
                        return attempt.error(std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            err.to_string(),
                        ));
                    }
                    attempt.follow()
                }
                Err(_) => attempt.error(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "Redirect target blocked by SSRF guard",
                )),
            }
        }))
        .build()
        .map_err(|e| CoreError::Validation(format!("Failed to initialize web client: {e}")))?;
    Ok(WEB_CLIENT.get_or_init(|| client))
}

/// Validates that a URL is strictly public `http://` or `https://` and does not target
/// localhost, private LANs, CGNAT/Tailscale, or cloud metadata IPs.
pub fn validate_public_web_url(raw: &str) -> Result<Url, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation("URL cannot be empty".to_string()));
    }
    let url = Url::parse(trimmed)
        .map_err(|e| CoreError::Validation(format!("Invalid URL '{trimmed}': {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(CoreError::Validation(format!(
            "Only http:// and https:// URLs are allowed (got '{}')",
            url.scheme()
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(CoreError::Validation(
            "URLs with embedded credentials are not allowed".to_string(),
        ));
    }
    let host = url
        .host_str()
        .ok_or_else(|| CoreError::Validation("URL must include a hostname".to_string()))?
        .trim_end_matches('.')
        .to_ascii_lowercase();

    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".home.arpa")
    {
        return Err(CoreError::Validation(format!(
            "Blocked private/local host '{host}'"
        )));
    }

    let stripped = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = stripped.parse::<IpAddr>() {
        if is_non_public_ip(ip) {
            return Err(CoreError::Validation(format!(
                "Blocked non-public IP address '{ip}'"
            )));
        }
    }

    Ok(url)
}

pub(crate) async fn verify_dns_public(url: &Url, cancel: &CancellationToken) -> Result<(), CoreError> {
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    let port = url.port_or_known_default().unwrap_or(80);
    let lookup: Vec<SocketAddr> = tokio::select! {
        _ = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = tokio::net::lookup_host((host, port)) => res.map_err(|e| {
            CoreError::Validation(format!("Could not resolve host '{host}': {e}"))
        })?.collect(),
    };
    if lookup.is_empty() {
        return Err(CoreError::Validation(format!(
            "Could not resolve host '{host}'"
        )));
    }
    for addr in lookup {
        if is_non_public_ip(addr.ip()) {
            return Err(CoreError::Validation(format!(
                "Host '{host}' resolved to non-public IP {}",
                addr.ip()
            )));
        }
    }
    Ok(())
}

async fn read_bounded_bytes(
    resp: reqwest::Response,
    max_bytes: usize,
    cancel: &CancellationToken,
) -> Result<(Vec<u8>, bool), CoreError> {
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::new();
    let mut truncated = false;
    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => return Err(CoreError::Cancelled),
            item = stream.next() => item,
        };
        let Some(chunk_res) = next else {
            break;
        };
        let chunk = chunk_res
            .map_err(|e| CoreError::Validation(format!("Download interrupted: {}", e.without_url())))?;
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            truncated = true;
            break;
        }
        if chunk.len() > remaining {
            buf.extend_from_slice(&chunk[..remaining]);
            truncated = true;
            break;
        }
        buf.extend_from_slice(&chunk);
    }
    Ok((buf, truncated))
}

/// Structured web search result for Research Assistant source integrity.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WebSearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StructuredSearchResponse {
    pub provider: String,
    pub results: Vec<WebSearchResult>,
}

/// Runs real web search and returns structured `{ title, url, snippet }` records.
/// Never fabricates URLs or silently fakes results when search is unavailable.
pub async fn search_web_structured(
    query: &str,
    max_results: Option<usize>,
    tavily_api_key: Option<&str>,
    cancel: CancellationToken,
) -> Result<StructuredSearchResponse, CoreError> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation(
            "Search query cannot be empty.".to_string(),
        ));
    }
    let limit = max_results
        .unwrap_or(DEFAULT_SEARCH_RESULTS)
        .clamp(1, MAX_SEARCH_RESULTS);

    if let Some(key) = tavily_api_key.map(str::trim).filter(|k| !k.is_empty()) {
        let client = web_http_client()?;
        let body = json!({
            "api_key": key,
            "query": trimmed,
            "search_depth": "basic",
            "max_results": limit,
            "include_answer": false,
        });
        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(CoreError::Cancelled),
            res = client.post("https://api.tavily.com/search").json(&body).send() => res.map_err(|e| {
                CoreError::Validation(format!("Tavily search request failed: {}", e.without_url()))
            })?,
        };
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            return Err(CoreError::Validation(format!(
                "Tavily search returned HTTP {status}. Check your Tavily API key or retry."
            )));
        }
        let (bytes, _) = read_bounded_bytes(resp, 512 * 1024, &cancel).await?;
        let val: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|e| CoreError::Validation(format!("Invalid Tavily JSON response: {e}")))?;
        let results = val
            .get("results")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        let url = item.get("url").and_then(|v| v.as_str())?.trim().to_string();
                        if validate_public_web_url(&url).is_err() {
                            return None;
                        }
                        let title = item
                            .get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Untitled")
                            .trim()
                            .to_string();
                        let snippet = item
                            .get("content")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        Some(WebSearchResult {
                            title,
                            url,
                            snippet,
                        })
                    })
                    .take(limit)
                    .collect()
            })
            .unwrap_or_default();
        return Ok(StructuredSearchResponse {
            provider: "tavily".to_string(),
            results,
        });
    }

    let client = web_http_client()?;
    let mut url = Url::parse("https://html.duckduckgo.com/html/").expect("static ddg url");
    url.query_pairs_mut().append_pair("q", trimmed);

    let ddg_res = tokio::select! {
        _ = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = client
            .get(url)
            .header("Accept", "text/html")
            .header("Accept-Language", "en-US,en;q=0.9")
            .send() => res,
    };

    let mut ddg_rate_limited = false;
    if let Ok(resp) = ddg_res {
        let status = resp.status().as_u16();
        if status == 202 || status == 429 {
            ddg_rate_limited = true;
        } else if resp.status().is_success() {
            let (bytes, _) = read_bounded_bytes(resp, 512 * 1024, &cancel).await?;
            let html = String::from_utf8_lossy(&bytes);
            let parsed = parse_duckduckgo_html(&html, limit);
            if !parsed.is_empty() {
                return Ok(StructuredSearchResponse {
                    provider: "duckduckgo".to_string(),
                    results: parsed
                        .into_iter()
                        .filter(|(_, link, _)| validate_public_web_url(link).is_ok())
                        .map(|(title, url, snippet)| WebSearchResult {
                            title,
                            url,
                            snippet,
                        })
                        .collect(),
                });
            }
        }
    }

    if let Ok(browser_results) = search_bing_via_browser(trimmed, limit, &cancel).await {
        if !browser_results.is_empty() {
            return Ok(StructuredSearchResponse {
                provider: "bing_browser".to_string(),
                results: browser_results
                    .into_iter()
                    .filter(|(_, link, _)| validate_public_web_url(link).is_ok())
                    .map(|(title, url, snippet)| WebSearchResult {
                        title,
                        url,
                        snippet,
                    })
                    .collect(),
            });
        }
    }

    if ddg_rate_limited {
        Err(CoreError::Validation(
            "Web search was rate-limited (HTTP 202/429). Try again shortly or add an optional free Tavily key in Settings.".to_string(),
        ))
    } else {
        Ok(StructuredSearchResponse {
            provider: "duckduckgo".to_string(),
            results: Vec::new(),
        })
    }
}

/// Searches the live web at 0 DH: uses Tavily Free Tier if `tavily_api_key` is provided,
/// otherwise falls back to zero-config DuckDuckGo HTML search.
pub async fn execute_web_search(
    query: &str,
    max_results: Option<usize>,
    tavily_api_key: Option<&str>,
    cancel: CancellationToken,
) -> Result<String, CoreError> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation(
            "web_search requires a non-empty 'query'".to_string(),
        ));
    }
    let limit = max_results
        .unwrap_or(DEFAULT_SEARCH_RESULTS)
        .clamp(1, MAX_SEARCH_RESULTS);

    if let Some(key) = tavily_api_key.map(str::trim).filter(|k| !k.is_empty()) {
        return search_tavily(trimmed, limit, key, &cancel).await;
    }

    search_duckduckgo(trimmed, limit, &cancel).await
}

async fn search_tavily(
    query: &str,
    limit: usize,
    api_key: &str,
    cancel: &CancellationToken,
) -> Result<String, CoreError> {
    let client = web_http_client()?;
    let body = json!({
        "api_key": api_key,
        "query": query,
        "search_depth": "basic",
        "max_results": limit,
        "include_answer": true,
    });
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = client.post("https://api.tavily.com/search").json(&body).send() => res.map_err(|e| {
            CoreError::Validation(format!("Tavily search request failed: {}", e.without_url()))
        })?,
    };
    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        return Err(CoreError::Validation(format!(
            "Tavily search returned HTTP {status}. Check your TAVILY_API_KEY or retry."
        )));
    }
    let (bytes, _) = read_bounded_bytes(resp, 512 * 1024, cancel).await?;
    let val: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|e| CoreError::Validation(format!("Invalid Tavily JSON response: {e}")))?;

    let mut out = String::new();
    if let Some(ans) = val.get("answer").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("Summary: {}\n\n", ans.trim()));
    }
    if let Some(results) = val.get("results").and_then(|v| v.as_array()) {
        for (i, item) in results.iter().take(limit).enumerate() {
            let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("Untitled");
            let url = item.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let content = item.get("content").and_then(|v| v.as_str()).unwrap_or("");
            out.push_str(&format!("{}. {title}\n   URL: {url}\n   {}\n\n", i + 1, content.trim()));
        }
    }
    if out.trim().is_empty() {
        Ok(format!("No web results found for '{query}'."))
    } else {
        Ok(out.trim().to_string())
    }
}

fn format_search_results(results: Vec<(String, String, String)>) -> String {
    let mut out = String::new();
    for (i, (title, link, snippet)) in results.into_iter().enumerate() {
        out.push_str(&format!("{}. {title}\n   URL: {link}\n", i + 1));
        if !snippet.is_empty() {
            out.push_str(&format!("   {snippet}\n"));
        }
        out.push('\n');
    }
    out.trim().to_string()
}

/// Parses Bing SERP `<li class="b_algo">` blocks rendered by the local headless browser.
pub(crate) fn parse_bing_serp_html(html: &str, limit: usize) -> Vec<(String, String, String)> {
    let mut results = Vec::new();
    let mut seen_urls = std::collections::HashSet::new();
    let mut rest = html;

    while results.len() < limit {
        let Some(start) = rest.find("<li class=\"b_algo\"") else {
            break;
        };
        let after = &rest[start + 18..];
        let end = after.find("</li>").unwrap_or(after.len());
        let block = &after[..end];
        rest = if end < after.len() {
            &after[end + 5..]
        } else {
            ""
        };

        let Some(h2_start) = block.find("<h2") else {
            continue;
        };
        let h2_after = &block[h2_start..];
        let Some(h2_end) = h2_after.find("</h2>") else {
            continue;
        };
        let h2_block = &h2_after[..h2_end];

        let Some(href_idx) = h2_block.find("href=\"") else {
            continue;
        };
        let url_start = href_idx + 6;
        let Some(url_end) = h2_block[url_start..].find('"') else {
            continue;
        };
        let link = decode_html_entities(&h2_block[url_start..url_start + url_end]);
        if validate_public_web_url(&link).is_err() || !seen_urls.insert(link.clone()) {
            continue;
        }

        let title = decode_html_entities(&strip_tags(h2_block))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if title.is_empty() {
            continue;
        }

        let snippet = block
            .find("<p")
            .and_then(|p_idx| {
                let p_after = &block[p_idx..];
                let gt = p_after.find('>')?;
                let p_body = &p_after[gt + 1..];
                let p_end = p_body.find("</p>")?;
                Some(
                    decode_html_entities(&strip_tags(&p_body[..p_end]))
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" "),
                )
            })
            .unwrap_or_default();

        results.push((title, link, snippet));
    }

    results
}

async fn search_bing_via_browser(
    query: &str,
    limit: usize,
    cancel: &CancellationToken,
) -> Result<Vec<(String, String, String)>, CoreError> {
    let mut url = Url::parse("https://www.bing.com/search").expect("static bing url");
    url.query_pairs_mut().append_pair("q", query);
    let (dom, _, _) =
        crate::browser::dump_public_page_dom(url.as_str(), 5_500, cancel.clone()).await?;
    Ok(parse_bing_serp_html(&dom, limit))
}

async fn search_duckduckgo(
    query: &str,
    limit: usize,
    cancel: &CancellationToken,
) -> Result<String, CoreError> {
    let client = web_http_client()?;
    let mut url = Url::parse("https://html.duckduckgo.com/html/").expect("static ddg url");
    url.query_pairs_mut().append_pair("q", query);

    let ddg_res = tokio::select! {
        _ = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = client
            .get(url)
            .header("Accept", "text/html")
            .header("Accept-Language", "en-US,en;q=0.9")
            .send() => res,
    };

    let mut ddg_rate_limited = false;
    if let Ok(resp) = ddg_res {
        let status = resp.status().as_u16();
        if status == 202 || status == 429 {
            ddg_rate_limited = true;
        } else if resp.status().is_success() {
            let (bytes, _) = read_bounded_bytes(resp, 512 * 1024, cancel).await?;
            let html = String::from_utf8_lossy(&bytes);
            let results = parse_duckduckgo_html(&html, limit);
            if !results.is_empty() {
                return Ok(format_search_results(results));
            }
        }
    }

    // Automatic 0-DH fallback: render Bing search in the local headless browser (real TLS/JS, no HTTP 202).
    if let Ok(browser_results) = search_bing_via_browser(query, limit, cancel).await {
        if !browser_results.is_empty() {
            return Ok(format_search_results(browser_results));
        }
    }

    if ddg_rate_limited {
        Err(CoreError::Validation(
            "DuckDuckGo temporarily rate-limited web_search (HTTP 202/429) and local browser fallback returned no results. Try web_browse/web_fetch on a direct URL, or set a free TAVILY_API_KEY.".to_string(),
        ))
    } else {
        Ok(format!(
            "No web results extracted for '{query}'. Try web_browse/web_fetch on a direct public URL or rephrase the query."
        ))
    }
}

/// Fetches a public URL over HTTP/HTTPS with SSRF protection and extracts clean readable text.
pub async fn execute_web_fetch(
    raw_url: &str,
    max_chars: Option<usize>,
    cancel: CancellationToken,
) -> Result<String, CoreError> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    let url = validate_public_web_url(raw_url)?;
    verify_dns_public(&url, &cancel).await?;

    let client = web_http_client()?;
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = client.get(url.clone()).header("Accept", "text/html, text/plain, application/json;q=0.9").send() => res.map_err(|e| {
            CoreError::Validation(format!("Failed to fetch URL: {}", e.without_url()))
        })?,
    };
    let status = resp.status();
    let final_url = resp.url().to_string();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    if !status.is_success() {
        return Err(CoreError::Validation(format!(
            "Fetching {final_url} returned HTTP {}",
            status.as_u16()
        )));
    }

    let (bytes, bytes_truncated) = read_bounded_bytes(resp, MAX_FETCH_BYTES, &cancel).await?;
    let raw_text = String::from_utf8_lossy(&bytes);

    let extracted = if content_type.contains("text/plain")
        || content_type.contains("application/json")
        || content_type.contains("text/markdown")
    {
        raw_text.trim().to_string()
    } else {
        html_to_readable_text(&raw_text)
    };

    if extracted.len() < 40 {
        return Ok(format!(
            "URL: {final_url}\n\n(Very little readable text was found — this site may require JavaScript rendering or block automated fetches.)"
        ));
    }

    let char_cap = max_chars
        .unwrap_or(DEFAULT_FETCH_MAX_CHARS)
        .clamp(500, HARD_FETCH_MAX_CHARS);
    let total_chars = extracted.chars().count();
    let body: String = extracted.chars().take(char_cap).collect();
    let mut out = format!("URL: {final_url}\n\n{body}");
    if total_chars > char_cap || bytes_truncated {
        out.push_str(&format!(
            "\n\n[Truncated at {char_cap} chars]"
        ));
    }
    Ok(out)
}

pub(crate) fn parse_duckduckgo_html(html: &str, limit: usize) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while out.len() < limit {
        let Some(pos) = html[cursor..].find("result__a") else {
            break;
        };
        let abs = cursor + pos;
        // Backtrack to `<a ` tag start
        let tag_start = html[..abs].rfind("<a").unwrap_or(abs);
        let Some(tag_end_rel) = html[tag_start..].find("</a>") else {
            break;
        };
        let a_block = &html[tag_start..tag_start + tag_end_rel + 4];
        let href = extract_attr(a_block, "href").unwrap_or_default();
        let clean_url = unwrap_ddg_redirect(&href);
        let title = collapse_ws(&decode_html_entities(&strip_tags(a_block)));

        // Look ahead slightly for result__snippet before the next result__a
        let next_pos = html[tag_start + tag_end_rel + 4..]
            .find("result__a")
            .map(|p| tag_start + tag_end_rel + 4 + p)
            .unwrap_or(html.len().min(tag_start + tag_end_rel + 2400));
        let region = &html[tag_start + tag_end_rel + 4..next_pos];
        let snippet = if let Some(s_pos) = region.find("result__snippet") {
            if let Some(gt) = region[s_pos..].find('>') {
                let after = &region[s_pos + gt + 1..];
                let end = after.find("</a").or_else(|| after.find("</div")).unwrap_or(after.len().min(500));
                collapse_ws(&decode_html_entities(&strip_tags(&after[..end])))
            } else {
                String::new()
            }
        } else {
            String::new()
        };

        if !title.is_empty() && !clean_url.is_empty() && validate_public_web_url(&clean_url).is_ok() {
            out.push((title, clean_url, snippet));
        }
        cursor = tag_start + tag_end_rel + 4;
    }
    out
}

fn extract_attr(tag: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    if let Some(idx) = tag.find(&needle) {
        let rest = &tag[idx + needle.len()..];
        if let Some(end) = rest.find('"') {
            return Some(decode_html_entities(&rest[..end]));
        }
    }
    let needle_sq = format!("{attr}='");
    if let Some(idx) = tag.find(&needle_sq) {
        let rest = &tag[idx + needle_sq.len()..];
        if let Some(end) = rest.find('\'') {
            return Some(decode_html_entities(&rest[..end]));
        }
    }
    None
}

fn unwrap_ddg_redirect(raw: &str) -> String {
    let candidate = if raw.starts_with("//") {
        format!("https:{raw}")
    } else if raw.starts_with('/') {
        format!("https://duckduckgo.com{raw}")
    } else {
        raw.to_string()
    };
    if let Ok(parsed) = Url::parse(&candidate) {
        for (k, v) in parsed.query_pairs() {
            if k == "uddg" && v.starts_with("http") {
                return v.into_owned();
            }
        }
    }
    candidate
}

pub(crate) fn html_to_readable_text(html: &str) -> String {
    // Strip noisy non-content containers first (case-insensitive).
    let mut cleaned = html.to_string();
    for tag in ["script", "style", "noscript", "svg", "iframe", "template"] {
        cleaned = strip_tag_block(&cleaned, tag);
    }

    // Insert structural newlines for common block tags before stripping all remaining tags.
    let mut with_breaks = String::with_capacity(cleaned.len());
    let bytes = cleaned.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(end_rel) = cleaned[i..].find('>') {
                let tag_inner = cleaned[i + 1..i + end_rel].trim().to_ascii_lowercase();
                let tag_name = tag_inner
                    .trim_start_matches('/')
                    .split(|c: char| c.is_whitespace() || c == '/')
                    .next()
                    .unwrap_or("");
                if matches!(
                    tag_name,
                    "p" | "div" | "br" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
                        | "section" | "article" | "blockquote" | "pre"
                ) {
                    if tag_name == "li" && !tag_inner.starts_with('/') {
                        with_breaks.push_str("\n- ");
                    } else if matches!(tag_name, "h1" | "h2" | "h3") && !tag_inner.starts_with('/')
                    {
                        with_breaks.push_str("\n\n## ");
                    } else {
                        with_breaks.push('\n');
                    }
                }
                i += end_rel + 1;
                continue;
            }
        }
        let ch = cleaned[i..].chars().next().unwrap();
        with_breaks.push(ch);
        i += ch.len_utf8();
    }

    let decoded = decode_html_entities(&with_breaks);
    let mut lines = Vec::new();
    let mut blank_run = 0usize;
    for raw_line in decoded.lines() {
        let trimmed = collapse_ws(raw_line);
        if trimmed.is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !lines.is_empty() {
                lines.push(String::new());
            }
        } else {
            blank_run = 0;
            lines.push(trimmed);
        }
    }
    lines.join("\n").trim().to_string()
}

fn strip_tag_block(input: &str, tag: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}");
    let mut out = String::with_capacity(input.len());
    let mut idx = 0usize;
    while idx < input.len() {
        let Some(rel_open) = lower[idx..].find(&open_pat) else {
            out.push_str(&input[idx..]);
            break;
        };
        let open_pos = idx + rel_open;
        // Verify tag boundary (avoid matching `<header>` when stripping `<head>`)
        let next_byte = lower.as_bytes().get(open_pos + open_pat.len()).copied();
        if !matches!(next_byte, Some(b'>' | b' ' | b'\t' | b'\n' | b'\r' | b'/')) {
            out.push_str(&input[idx..open_pos + open_pat.len()]);
            idx = open_pos + open_pat.len();
            continue;
        }
        out.push_str(&input[idx..open_pos]);
        if let Some(rel_close) = lower[open_pos..].find(&close_pat) {
            let close_start = open_pos + rel_close;
            if let Some(gt) = lower[close_start..].find('>') {
                idx = close_start + gt + 1;
                continue;
            }
        }
        // Unclosed block: drop remainder
        break;
    }
    out
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn decode_html_entities(s: &str) -> String {
    let basic = s
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ");

    // Decode simple numeric entities like &#x27; or &#8217;
    let mut out = String::with_capacity(basic.len());
    let mut rest = basic.as_str();
    while let Some(amp) = rest.find("&#") {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 2..];
        if let Some(semi) = after.find(';').filter(|&p| p <= 10) {
            let code = &after[..semi];
            let parsed = if let Some(hex) = code.strip_prefix('x').or_else(|| code.strip_prefix('X')) {
                u32::from_str_radix(hex, 16).ok()
            } else {
                code.parse::<u32>().ok()
            };
            if let Some(ch) = parsed.and_then(char::from_u32) {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push_str("&#");
        rest = after;
    }
    out.push_str(rest);
    out
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectedCitationSource {
    pub url: String,
    pub visited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitationValidationReport {
    pub verified: bool,
    pub cited_urls: Vec<String>,
    pub verified_visited_urls: Vec<String>,
    pub verified_snippet_urls: Vec<String>,
    pub unknown_urls: Vec<String>,
}

fn normalize_citation_url(raw: &str) -> Option<String> {
    let mut cleaned = raw.trim().to_string();
    while let Some(last) = cleaned.chars().last() {
        let strip = matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | ']' | '>' | '"' | '\'' | '*')
            || (last == ')' && cleaned.matches(')').count() > cleaned.matches('(').count());
        if strip {
            cleaned.pop();
        } else {
            break;
        }
    }
    let mut parsed = Url::parse(&cleaned).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    parsed.set_fragment(None);
    let mut out = parsed.to_string();
    if parsed.path() != "/" && out.ends_with('/') && parsed.query().is_none() {
        out.pop();
    }
    Some(out)
}

fn extract_cited_urls(report: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let bytes = report.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let rest = &report[i..];
        let matched = rest.starts_with("https://") || rest.starts_with("http://");
        if matched {
            let end_rel = rest
                .find(|c: char| {
                    c.is_whitespace()
                        || matches!(
                            c,
                            '<' | '>' | '"' | '\'' | '`' | '{' | '}' | '|' | '^' | '[' | ']'
                        )
                })
                .unwrap_or(rest.len());
            if let Some(norm) = normalize_citation_url(&rest[..end_rel]) {
                if seen.insert(norm.clone()) {
                    out.push(norm);
                }
            }
            i += end_rel.max(1);
        } else {
            let ch = rest.chars().next().unwrap();
            i += ch.len_utf8();
        }
    }
    out
}

/// Validates URLs cited in a generated research report against the URLs collected for that run.
/// Keeps visited pages distinct from snippet-only results, and withholds `verified` if any
/// cited URL was not collected or if zero collected URLs were cited.
pub fn validate_research_citations(
    report: &str,
    sources: &[CollectedCitationSource],
) -> CitationValidationReport {
    let mut known: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
    for src in sources {
        if let Some(norm) = normalize_citation_url(&src.url) {
            known
                .entry(norm)
                .and_modify(|v| *v = *v || src.visited)
                .or_insert(src.visited);
        }
    }

    let cited_urls = extract_cited_urls(report);
    let mut verified_visited_urls = Vec::new();
    let mut verified_snippet_urls = Vec::new();
    let mut unknown_urls = Vec::new();

    for url in &cited_urls {
        match known.get(url) {
            Some(true) => verified_visited_urls.push(url.clone()),
            Some(false) => verified_snippet_urls.push(url.clone()),
            None => unknown_urls.push(url.clone()),
        }
    }

    let verified = unknown_urls.is_empty()
        && (!verified_visited_urls.is_empty() || !verified_snippet_urls.is_empty());

    CitationValidationReport {
        verified,
        cited_urls,
        verified_visited_urls,
        verified_snippet_urls,
        unknown_urls,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssrf_guard_blocks_private_loopback_metadata_and_non_http_urls() {
        for bad in [
            "http://localhost:8080/admin",
            "http://127.0.0.1/secret",
            "http://169.254.169.254/latest/meta-data/",
            "http://10.0.0.5/",
            "http://192.168.1.1/",
            "http://172.16.0.1/",
            "http://100.64.0.1/",
            "http://[::1]:47831/health",
            "http://router.local/",
            "file:///C:/Windows/System32/cmd.exe",
            "https://user:pass@example.com/",
        ] {
            assert!(
                validate_public_web_url(bad).is_err(),
                "Expected SSRF guard to block {bad}"
            );
        }
        assert!(validate_public_web_url("https://example.com/flights?from=CMN&to=MAD").is_ok());
    }

    #[test]
    fn parses_duckduckgo_html_and_unwraps_uddg_redirects() {
        let sample = r#"
          <div class="result">
            <a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.ryanair.com%2Fcheap-flights&amp;rut=abc">Ryanair &amp; Cheap Flights</a>
            <a class="result__snippet">Fly from Casablanca to Madrid from &#8364;29.</a>
          </div>
        "#;
        let res = parse_duckduckgo_html(sample, 5);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].0, "Ryanair & Cheap Flights");
        assert_eq!(res[0].1, "https://www.ryanair.com/cheap-flights");
        assert!(res[0].2.contains("€29"));

        let bing_html = r#"
          <li class="b_algo" data-id=""><h2><a target="_blank" href="https://inwi.ma/"><strong>Inwi</strong> Maroc &amp; Offres</a></h2><p>Des offres fibre et 5G.</p></li>
          <li class="b_algo"><h2><a href="http://127.0.0.1/bad">Local</a></h2><p>Skip</p></li>
        "#;
        let bing_res = parse_bing_serp_html(bing_html, 5);
        assert_eq!(bing_res.len(), 1);
        assert_eq!(bing_res[0].0, "Inwi Maroc & Offres");
        assert_eq!(bing_res[0].1, "https://inwi.ma/");
        assert_eq!(bing_res[0].2, "Des offres fibre et 5G.");
    }

    #[test]
    fn html_to_readable_text_strips_scripts_and_preserves_structure() {
        let html = r#"
          <html><head><style>.x{color:red}</style><script>alert(1)</script></head>
          <body><h1>Morocco to Spain</h1><p>Direct flights daily.</p><ul><li>Casablanca &rarr; Madrid</li><li>Tangier</li></ul></body></html>
        "#;
        let text = html_to_readable_text(html);
        assert!(!text.contains("alert(1)"));
        assert!(!text.contains("color:red"));
        assert!(text.contains("## Morocco to Spain"));
        assert!(text.contains("Direct flights daily."));
        assert!(text.contains("- Tangier"));
    }

    #[test]
    fn search_parser_never_fabricates_urls_on_empty_or_private_results() {
        assert!(parse_duckduckgo_html("<html><body>No results</body></html>", 5).is_empty());
        let private_only = r#"
          <div class="result">
            <a class="result__a" href="http://127.0.0.1:8080/internal">Internal</a>
            <a class="result__snippet">Should never be returned.</a>
          </div>
        "#;
        let parsed = parse_duckduckgo_html(private_only, 5);
        assert!(parsed
            .into_iter()
            .all(|(_, url, _)| validate_public_web_url(&url).is_ok()));
    }

    #[test]
    fn validate_research_citations_flags_invented_urls_and_preserves_visited_vs_snippet() {
        let sources = vec![
            CollectedCitationSource {
                url: "https://tauri.app/docs/start/".into(),
                visited: true,
            },
            CollectedCitationSource {
                url: "https://example.org/benchmark".into(),
                visited: false,
            },
        ];
        let report = "Tauri uses system webviews (https://tauri.app/docs/start/#intro). \
            See also [bench](https://example.org/benchmark), and https://invented.example.com/fake.";
        let res = validate_research_citations(report, &sources);
        assert!(!res.verified, "unknown URL must withhold verified status");
        assert_eq!(res.verified_visited_urls, vec!["https://tauri.app/docs/start"]);
        assert_eq!(res.verified_snippet_urls, vec!["https://example.org/benchmark"]);
        assert_eq!(res.unknown_urls, vec!["https://invented.example.com/fake"]);
    }

    #[test]
    fn validate_research_citations_verifies_when_all_urls_known() {
        let sources = vec![
            CollectedCitationSource {
                url: "https://tauri.app/v2".into(),
                visited: true,
            },
            CollectedCitationSource {
                url: "https://rust-lang.org/learn".into(),
                visited: false,
            },
        ];
        let report = "Sources: https://tauri.app/v2 and https://rust-lang.org/learn.";
        let res = validate_research_citations(report, &sources);
        assert!(res.verified);
        assert!(res.unknown_urls.is_empty());
        assert_eq!(res.verified_visited_urls.len(), 1);
        assert_eq!(res.verified_snippet_urls.len(), 1);

        let empty = validate_research_citations("No links here.", &sources);
        assert!(!empty.verified);
    }
}
