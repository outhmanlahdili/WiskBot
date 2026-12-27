use super::*;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
};

const ISSUE: &str = r#"{"number":8,"title":"Crash","body":"Opening a tab","state":"open"}"#;

#[tokio::test]
async fn legacy_and_read_only_watches_cannot_post() {
    let mut watch: Watch = serde_json::from_value(serde_json::json!({
        "bot": "wisk",
        "repo": "org/project",
        "since": "start",
        "cursor": 8,
        "notice": "",
        "draft": { "number": 8, "title": "Crash", "body": "Which version?", "sending": false },
    }))
    .unwrap();
    assert_eq!(watch.access, Access::Off);
    for access in [Access::Off, Access::ReadOnly] {
        watch.access = access;
        let result = post(
            Path::new(""),
            &client().unwrap(),
            "invalid URL",
            &watch,
            "unused",
            || panic!("Posting must be blocked before approval is recorded."),
        )
        .await;
        assert_eq!(
            result.unwrap_err(),
            "Enable Writes ask first for this bot before approving."
        );
    }
}

// One request per connection so the exact order and number of writes are checked.
fn mock(steps: Vec<(&'static str, u16, String)>) -> (String, std::thread::JoinHandle<()>) {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", socket.local_addr().unwrap());
    let task = std::thread::spawn(move || {
        for (expected, status, reply) in steps {
            let (mut conn, _) = socket.accept().unwrap();
            let mut reader = BufReader::new(&conn);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut headers).unwrap() > 0);
            }
            assert!(headers.starts_with(expected), "{headers}");
            let length = headers
                .lines()
                .find_map(|s| s.strip_prefix("content-length: "))
                .unwrap_or("0")
                .parse()
                .unwrap();
            let mut buf = vec![0; length];
            reader.read_exact(&mut buf).unwrap();
            let body = String::from_utf8(buf).unwrap();
            if expected.ends_with("/comments") {
                assert!(headers.contains("Bearer mock-key"));
                assert_eq!(body, r#"{"body":"Which version?"}"#);
            } else {
                assert!(!headers.contains("mock-key"));
                if expected == "POST /api/chat" {
                    assert!(body.contains("Opening a tab"));
                }
            }
            write!(
                conn,
                "HTTP/1.1 {status} Mock\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        }
    });
    (base, task)
}

#[test]
fn repo_paths_are_scoped() {
    assert!(validate("org/project-1").is_ok());
    for bad in [
        "../project",
        "org/..",
        "org/x?y",
        "a/b/c",
        "a/%2f",
        "a/",
        "https://evil.test",
    ] {
        assert!(validate(bad).is_err());
    }
}

#[tokio::test]
async fn detect_draft_reload_and_approve_once() {
    let old = r#"{"number":7,"title":"Old","state":"open"}"#;
    let pr = r#"{"number":9,"title":"PR","state":"open","pull_request":{}}"#;
    let closed = r#"{"number":10,"title":"Closed","state":"closed"}"#;
    let (base,server)=mock(vec![
        ("GET /org/project/issues?",200,format!("[{old}]")),
        ("GET /org/project/issues?",200,format!("[{closed},{pr},{ISSUE},{old}]")),
        ("POST /api/chat",200,"{\"message\":{\"role\":\"assistant\",\"content\":\"Which version?\"},\"done\":false}\n{\"done\":true}\n".into()),
        ("GET /org/project/issues/8 ",200,ISSUE.into()),
        ("POST /org/project/issues/8/comments",201,"{}".into()),
        ("GET /org/project/issues/8 ",200,ISSUE.into()),
    ]);
    let http = client().unwrap();
    let repo = "org/project";
    let (cursor, none) = scan(&http, &base, repo, None).await.unwrap();
    assert_eq!(cursor, 7);
    assert!(none.is_none());
    let (_, i) = scan(&http, &base, repo, Some(cursor)).await.unwrap();
    let i = i.unwrap();
    assert_eq!(i.number, 8);
    let body = compose(
        ProviderRequestConfig {
            provider: "ollama".into(),
            api_format: None,
            requires_api_key: None,
            model_id: "test".into(),
            base_url: Some(base.clone()),
            api_key: None,
            temperature: 0.2,
            reasoning_effort: wiskbot_core::ReasoningEffort::Low,
        },
        &i,
    )
    .await
    .unwrap();
    assert_eq!(body, "Which version?");
    let dir = std::env::temp_dir().join(format!(
        "wisk-github-{}",
        chrono::Utc::now().timestamp_nanos_opt().unwrap()
    ));
    let review = Watch {
        access: Access::WritesAskFirst,
        bot: "wisk".into(),
        repo: repo.into(),
        since: "start".into(),
        cursor: 8,
        notice: String::new(),
        draft: Some(Draft {
            number: 8,
            title: i.title,
            body,
            sending: false,
        }),
    };
    replace(&dir, None, Some(&review)).unwrap();
    let persisted = load(&dir).unwrap().unwrap();
    assert_eq!(review, persisted);
    let mut altered = persisted.clone();
    altered.draft.as_mut().unwrap().body.push('!');
    assert!(replace(&dir, Some(&altered), None).is_err());
    let done = post(&dir, &http, &base, &review, "mock-key", || Ok(()))
        .await
        .unwrap();
    assert!(done.draft.is_none());
    assert!(post(&dir, &http, &base, &persisted, "mock-key", || panic!(
        "duplicate approval"
    ))
    .await
    .is_err());
    server.join().unwrap();
    assert_eq!(load(&dir).unwrap(), Some(done));
    fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn rejection_and_uncertain_post_never_resend() {
    let dir = std::env::temp_dir().join(format!(
        "wisk-github-reject-{}",
        chrono::Utc::now().timestamp_nanos_opt().unwrap()
    ));
    let mut w = Watch {
        access: Access::WritesAskFirst,
        bot: "wisk".into(),
        repo: "org/project".into(),
        since: "start".into(),
        cursor: 8,
        notice: String::new(),
        draft: Some(Draft {
            number: 8,
            title: "Crash".into(),
            body: "Which version?".into(),
            sending: false,
        }),
    };
    replace(&dir, None, Some(&w)).unwrap();
    dismiss(&dir, &w).unwrap();
    let denied = load(&dir).unwrap().unwrap();
    assert!(denied.draft.is_none());
    assert_eq!(denied.cursor, 8);
    assert!(dismiss(&dir, &w).is_err());

    w.since = "new session".into();
    replace(&dir, Some(&denied), Some(&w)).unwrap();
    let (base, server) = mock(vec![
        ("GET /org/project/issues/8 ", 200, ISSUE.into()),
        ("POST /org/project/issues/8/comments", 502, "{}".into()),
    ]);
    let http = client().unwrap();
    assert!(post(&dir, &http, &base, &w, "mock-key", || Ok(()))
        .await
        .is_err());
    server.join().unwrap();
    let pending = load(&dir).unwrap().unwrap();
    assert!(pending.draft.as_ref().unwrap().sending);
    assert!(post(&dir, &http, &base, &pending, "mock-key", || panic!())
        .await
        .is_err());
    assert!(!fs::read_to_string(dir.join("github.json"))
        .unwrap()
        .contains("mock-key"));
    fs::remove_dir_all(dir).unwrap();
}
