use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::run_state::Progress;
use crate::scheduler::{with_store, Scheduler};
use crate::{
    builtin_tool_specs, evaluate_tool_policy, execute_command_tool, execute_sync_tool,
    is_builtin_provider, now_rfc3339, parse_tool_call_from_response, prepare_context_messages,
    provider_requires_api_key, resolve_and_validate_provider_url, stream_chat_turn,
    validate_bot_id, validate_request_id, ApprovalDecision, ApprovalOutcome, AuditEntry, BotStore,
    ChatMessage, ChatRole, CoreError, PolicyVerdict, ProviderApiFormat, ProviderMessage,
    ProviderRequestConfig, ProviderStore, QueuedApproval, QueuedApprovalStatus,
    ResolveQueuedApprovalResponse, RoutineConfig, ToolCall, ToolCallRecord, ToolRiskLevel,
    TriggerRunResponse,
};
use tokio_util::sync::CancellationToken;

pub(crate) const MAX_HEADLESS_TOOL_TURNS: usize = 12;
const MAX_HISTORY_OUTPUT_CHARS: usize = 16_384;

static DAEMON_TOOL_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_tool_record_id() -> String {
    let seq = DAEMON_TOOL_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    format!("dtool_{pid}_{seq}")
}

fn truncate_output(text: &str) -> String {
    let total = text.chars().count();
    if total <= MAX_HISTORY_OUTPUT_CHARS {
        return text.to_string();
    }
    let prefix: String = text.chars().take(MAX_HISTORY_OUTPUT_CHARS).collect();
    format!("{prefix}\n\n[Truncated at {MAX_HISTORY_OUTPUT_CHARS} chars]")
}

async fn log_audit_async(
    store: &Arc<Mutex<BotStore>>,
    bot_id: &str,
    record: &ToolCallRecord,
    status_label: &str,
) -> Result<(), CoreError> {
    let entry = AuditEntry::new(
        bot_id.to_string(),
        record.tool.clone(),
        record.arguments_preview.clone(),
        record.risk_level,
        record.decision,
        status_label.to_string(),
        record.output.clone(),
    );
    let bot_owned = bot_id.to_string();
    with_store(Arc::clone(store), move |s| {
        s.append_audit_entry(&bot_owned, &entry)
    })
    .await
}

/// Runs a scheduled or manually triggered job for a bot headlessly.
/// Safe read-only tools allowed by policy execute automatically; any action requiring user approval
/// (such as `write_file`, `run_command`, sensitive reads, or memory replacement) is NEVER executed
/// headlessly—it is queued into `<data_dir>/pending_approvals.json` for desktop review.
pub(crate) async fn execute_headless_run(
    host: &Scheduler,
    progress: &mut Progress,
    resume: Option<String>,
    bot_id: String,
    routine: Option<RoutineConfig>,
    prompt_override: Option<String>,
    cancel: CancellationToken,
) -> Result<TriggerRunResponse, CoreError> {
    validate_bot_id(&bot_id)?;
    let store = host.store.clone();
    let data_dir = host.data_dir.clone();
    let secret = host.secret;

    let bot_id_load = bot_id.clone();
    let (bot, history) = with_store(Arc::clone(&store), move |s| {
        let bot = s.runtime_bot(&bot_id_load)?;
        let history = s.load_messages(&bot_id_load)?;
        Ok((bot, history))
    })
    .await?;

    let cfg = bot.config.clone().ok_or_else(|| {
        CoreError::Validation(format!(
            "Bot '{bot_id}' has an invalid config.json and cannot run headlessly"
        ))
    })?;

    if cfg.execution_target != host.target {
        return Err(CoreError::Validation(
            "Routine execution target changed".into(),
        ));
    }
    crate::validation::validate_bot_config(&cfg)?;
    if let Some(r) = routine.as_ref() {
        if !cfg.schedule.routines.contains(r) {
            return Err(CoreError::Validation(
                "The routine changed during dispatch.".into(),
            ));
        }
    }

    let provider_for_meta = cfg.model.provider.clone();
    let bot_base_override = cfg.model.base_url.clone();
    let data_dir_for_providers = data_dir.clone();
    let (api_format_override, requires_key_override, effective_base_url) =
        tokio::task::spawn_blocking(
            move || -> Result<(Option<ProviderApiFormat>, Option<bool>, Option<String>), CoreError> {
                let pstore = ProviderStore::new(data_dir_for_providers);
                if let Some(custom) = pstore.get_custom_provider(&provider_for_meta)? {
                    let base = bot_base_override
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or(Some(custom.base_url));
                    return Ok((Some(custom.api_format), Some(custom.requires_api_key), base));
                }

                if !is_builtin_provider(&provider_for_meta) {
                    return Err(CoreError::Validation(format!(
                        "Unsupported or missing provider '{}'",
                        provider_for_meta
                    )));
                }

                let base = if !provider_requires_api_key(&provider_for_meta) {
                    bot_base_override
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or(pstore.local_base_url(&provider_for_meta)?)
                } else {
                    bot_base_override
                };
                Ok((None, None, base))
            },
        )
        .await
        .map_err(|e| CoreError::Validation(format!("Provider config lookup failed: {e}")))??;

    let validated_base_url =
        resolve_and_validate_provider_url(&cfg.model.provider, effective_base_url.as_deref())?;

    let provider_for_secret = cfg.model.provider.clone();
    let api_key = tokio::task::spawn_blocking(move || secret(&provider_for_secret))
        .await
        .map_err(|e| CoreError::Validation(format!("Credential lookup task failed: {e}")))??;

    let requires_key =
        requires_key_override.unwrap_or_else(|| provider_requires_api_key(&cfg.model.provider));
    if requires_key && api_key.is_none() {
        return Err(CoreError::Validation(format!(
            "Missing API key for '{}' (configure in OS keyring or environment variable)",
            cfg.model.provider
        )));
    }

    let routine_id = routine.as_ref().map(|r| r.id.clone());
    let routine_name = routine.as_ref().map(|r| r.name.clone());

    let user_prompt = if let Some(custom) = prompt_override
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        custom
    } else if let Some(ref r) = routine {
        let label = match progress.trigger {
            crate::run_state::Trigger::Manual => "Manual routine",
            crate::run_state::Trigger::Scheduled => "Scheduled routine",
            crate::run_state::Trigger::CatchUp => "Catch-up",
        };
        format!("[{label}: {}]\n{}", r.name, r.prompt)
    } else {
        "[Manual run]\nReview your active context in SKILL.md and MEMORY.md and report any updates or recommended next steps.".to_string()
    };

    // Prepare context in memory first so a failing/offline provider never spams `history.jsonl`.
    let user_msg = ChatMessage::new(ChatRole::User, user_prompt, None, None);
    let mut history_with_prompt = history;
    if resume.is_some() {
        let start = history_with_prompt
            .iter()
            .position(|m| Some(&m.id) == progress.trigger_message_id.as_ref());
        let paused = history_with_prompt
            .iter()
            .position(|m| Some(&m.id) == progress.paused_message_id.as_ref());
        let (Some(start), Some(paused)) = (start, paused) else {
            return Err(CoreError::Validation(
                "Routine history is no longer available.".into(),
            ));
        };
        if paused <= start {
            return Err(CoreError::Validation(
                "Invalid routine history order.".into(),
            ));
        }
        // Keep the original request in focus even if another routine ran during review.
        history_with_prompt.truncate(start + 1);
    } else {
        progress.trigger_message_id = Some(user_msg.id.clone());
        history_with_prompt.push(user_msg.clone());
    }
    let prepared = prepare_context_messages(&bot, &history_with_prompt);

    let req_cfg = ProviderRequestConfig {
        provider: cfg.model.provider.clone(),
        api_format: api_format_override,
        model_id: cfg.model.model_id.clone(),
        base_url: Some(validated_base_url),
        api_key,
        requires_api_key: requires_key_override,
        temperature: cfg.model.temperature,
        reasoning_effort: cfg.model.reasoning_effort,
    };

    let mut conversation_messages: Vec<ProviderMessage> = prepared.messages;
    let mut collected_tools: Vec<ToolCallRecord> = Vec::new();
    let mut queued_approvals: Vec<QueuedApproval> = Vec::new();
    let mut final_text = String::new();
    let mut status_label = "failed".to_string();
    let mut user_msg_persisted = resume.is_some();
    if let Some(result) = resume {
        let instruction = "Continue the original routine. Do not repeat the action.";
        conversation_messages.push(ProviderMessage::text(
            ChatRole::User,
            format!("[Approved Tool Result] {result}\n{instruction}"),
        ));
    }

    let tool_specs = builtin_tool_specs(&cfg.permissions);

    for turn in MAX_HEADLESS_TOOL_TURNS - progress.remaining_tool_turns..MAX_HEADLESS_TOOL_TURNS {
        progress.remaining_tool_turns = MAX_HEADLESS_TOOL_TURNS - turn - 1;
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let stream_res = stream_chat_turn(
            &req_cfg,
            &conversation_messages,
            &tool_specs,
            cancel.clone(),
            |_| {},
        )
        .await?;
        let turn_output = stream_res.text;
        let native_first = stream_res.tool_calls.into_iter().next();

        // Persist the routine trigger message once the provider has actually responded.
        if !user_msg_persisted {
            let bot_for_append = bot_id.clone();
            let msg_clone = user_msg.clone();
            with_store(Arc::clone(&store), move |s| {
                s.append_message(&bot_for_append, &msg_clone)
            })
            .await?;
            user_msg_persisted = true;
        }

        let parsed_res = if let Some(native) = native_first {
            ToolCall::from_native(&native.name, native.arguments).map(|call| {
                Some(crate::ParsedToolResponse {
                    preamble: turn_output.clone(),
                    call,
                })
            })
        } else {
            parse_tool_call_from_response(&turn_output)
        };

        match parsed_res {
            Ok(None) => {
                status_label = "completed".into();
                final_text = turn_output;
                break;
            }
            Err(validation_err) => {
                let record = ToolCallRecord {
                    id: next_tool_record_id(),
                    tool: "invalid_tool_call".to_string(),
                    arguments_preview: "Invalid or blocked tool syntax".to_string(),
                    risk_level: ToolRiskLevel::Low,
                    decision: ApprovalOutcome::Blocked,
                    ok: false,
                    output: validation_err.to_string(),
                };
                log_audit_async(&store, &bot_id, &record, "blocked").await?;
                collected_tools.push(record);

                conversation_messages.push(ProviderMessage::text(ChatRole::Assistant, turn_output));
                conversation_messages.push(ProviderMessage::text(
                    ChatRole::User,
                    format!(
                        "[Tool Error] {validation_err}. Please fix the tool call or answer directly."
                    ),
                ));

                if turn == MAX_HEADLESS_TOOL_TURNS - 1 {
                    final_text = format!(
                        "Reached the headless per-run tool limit ({MAX_HEADLESS_TOOL_TURNS}) due to invalid tool syntax."
                    );
                }
            }
            Ok(Some(parsed)) => {
                let tool_name = parsed.call.name().to_string();
                let args_preview = parsed.call.arguments_preview();
                let risk_level = parsed.call.risk_level();

                let bot_perm_id = bot_id.clone();
                let (fresh_perms, target) = with_store(Arc::clone(&store), move |s| {
                    s.runtime_bot(&bot_perm_id)?
                        .config
                        .map(|c| (c.permissions, c.execution_target))
                        .ok_or_else(|| {
                            CoreError::Validation("Bot config.json is invalid".to_string())
                        })
                })
                .await?;

                if target != host.target || fresh_perms.sandbox != cfg.permissions.sandbox {
                    return Err(CoreError::Validation("Execution environment changed. Run again.".into()));
                }
                match evaluate_tool_policy(&parsed.call, &fresh_perms, false) {
                    PolicyVerdict::AutoAllow => {
                        let allowed_root = fresh_perms
                            .allowed_root
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(PathBuf::from);

                        let exec_res = match &parsed.call {
                            call if fresh_perms.sandbox && crate::sandbox::handles(call) => {
                                crate::sandbox::execute(&data_dir, &bot_id, call, cancel.clone()).await
                            }
                            crate::ToolCall::WebSearch { query, max_results } => {
                                let tavily_key = std::env::var("TAVILY_API_KEY")
                                    .ok()
                                    .map(|v| v.trim().to_string())
                                    .filter(|v| !v.is_empty());
                                crate::execute_web_search(
                                    query,
                                    *max_results,
                                    tavily_key.as_deref(),
                                    cancel.clone(),
                                )
                                .await
                            }
                            crate::ToolCall::WebFetch { url, max_chars } => {
                                crate::execute_web_fetch(url, *max_chars, cancel.clone()).await
                            }
                            crate::ToolCall::WebBrowse {
                                url,
                                wait_ms,
                                max_chars,
                            } => {
                                crate::execute_web_browse(url, *wait_ms, *max_chars, cancel.clone())
                                    .await
                            }
                            _ => {
                                let call_clone = parsed.call.clone();
                                let bot_exec = bot_id.clone();
                                let data_dir_exec = data_dir.clone();
                                let cancel_exec = cancel.clone();
                                with_store(Arc::clone(&store), move |s| {
                                    execute_sync_tool(
                                        &call_clone,
                                        allowed_root.as_deref(),
                                        Some(data_dir_exec.as_path()),
                                        &bot_exec,
                                        s,
                                        &cancel_exec,
                                    )
                                })
                                .await
                            }
                        };

                        let (ok, raw_output) = match exec_res {
                            Ok(out) => (true, out),
                            Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
                            Err(err) => (false, err.to_string()),
                        };

                        let record = ToolCallRecord {
                            id: next_tool_record_id(),
                            tool: tool_name.clone(),
                            arguments_preview: args_preview,
                            risk_level,
                            decision: ApprovalOutcome::AutoAllowed,
                            ok,
                            output: truncate_output(&raw_output),
                        };
                        log_audit_async(
                            &store,
                            &bot_id,
                            &record,
                            if ok { "success" } else { "error" },
                        )
                        .await?;
                        collected_tools.push(record);

                        conversation_messages
                            .push(ProviderMessage::text(ChatRole::Assistant, turn_output));
                        conversation_messages.push(ProviderMessage::text(
                            ChatRole::User,
                            format!(
                                "[Tool Result: {tool_name} ({})]\n{raw_output}",
                                if ok { "success" } else { "error" }
                            ),
                        ));

                        if turn == MAX_HEADLESS_TOOL_TURNS - 1 {
                            final_text = format!(
                                "Reached the headless per-run tool limit ({MAX_HEADLESS_TOOL_TURNS})."
                            );
                        }
                    }
                    PolicyVerdict::Deny { reason } => {
                        let record = ToolCallRecord {
                            id: next_tool_record_id(),
                            tool: tool_name.clone(),
                            arguments_preview: args_preview,
                            risk_level,
                            decision: ApprovalOutcome::Blocked,
                            ok: false,
                            output: reason.clone(),
                        };
                        log_audit_async(&store, &bot_id, &record, "blocked").await?;
                        collected_tools.push(record);

                        conversation_messages
                            .push(ProviderMessage::text(ChatRole::Assistant, turn_output));
                        conversation_messages.push(ProviderMessage::text(
                            ChatRole::User,
                            format!("[Tool Blocked: {tool_name}] {reason}"),
                        ));

                        if turn == MAX_HEADLESS_TOOL_TURNS - 1 {
                            final_text = format!(
                                "Reached the headless per-run tool limit ({MAX_HEADLESS_TOOL_TURNS}) after blocked tool requests."
                            );
                        }
                    }
                    PolicyVerdict::RequireApproval { .. } => {
                        // Safety first: NEVER execute gated actions headlessly.
                        let mut queued = QueuedApproval::new(
                            bot_id.clone(),
                            routine_id.clone(),
                            routine_name.clone(),
                            parsed.call.clone(),
                        );
                        if let Some(r) = routine.as_ref() {
                            progress.context_tag =
                                Some(crate::scheduler::context_tag(&bot, r, &parsed.call)?);
                        }
                        queued.trigger = Some(progress.trigger);
                        queued.execution_target = Some(host.target);
                        queued.sandbox = fresh_perms.sandbox;
                        queued.run_id = routine_id.as_ref().and(progress.run_id.clone());
                        progress.pending_approval_id = Some(queued.request_id.clone());
                        let saved_queued =
                            with_store(Arc::clone(&store), move |s| s.enqueue_approval(queued))
                                .await?;

                        let record = ToolCallRecord {
                            id: next_tool_record_id(),
                            tool: tool_name.clone(),
                            arguments_preview: args_preview,
                            risk_level,
                            decision: ApprovalOutcome::Queued,
                            ok: true,
                            output: format!(
                                "Queued for desktop approval (request_id: {}). Action was not executed headlessly.",
                                saved_queued.request_id
                            ),
                        };
                        log_audit_async(&store, &bot_id, &record, "queued_for_approval").await?;
                        collected_tools.push(record);
                        queued_approvals.push(saved_queued);

                        status_label = "awaiting_approval".to_string();
                        final_text = if parsed.preamble.is_empty() {
                            format!(
                                "Routine paused: `{tool_name}` requires your explicit approval in WiskBot Desktop."
                            )
                        } else {
                            format!(
                                "{}\n\n_Routine paused: `{tool_name}` is queued for your approval._",
                                parsed.preamble
                            )
                        };
                        break;
                    }
                }
            }
        }
    }

    let ran_at = now_rfc3339();
    let bot_id_finish = bot_id.clone();
    let provider_finish = req_cfg.provider;
    let model_finish = req_cfg.model_id;
    let tools_finish = collected_tools.clone();

    let assistant_message = with_store(Arc::clone(&store), move |s| {
        let saved_msg = if !final_text.trim().is_empty() || !tools_finish.is_empty() {
            let msg = ChatMessage::with_tools(
                ChatRole::Assistant,
                final_text,
                Some(provider_finish),
                Some(model_finish),
                tools_finish,
            );
            s.append_message(&bot_id_finish, &msg)?;
            Some(msg)
        } else {
            None
        };

        Ok(saved_msg)
    })
    .await?;

    progress.paused_message_id = assistant_message.as_ref().map(|m| m.id.clone());
    Ok(TriggerRunResponse {
        bot_id,
        routine_id,
        ran_at,
        assistant_message,
        queued_approvals,
        tool_calls: collected_tools,
        status: status_label,
    })
}

/// Atomically claims and resolves a queued headless approval.
/// Uses `claim_pending_approval` (`Pending -> Approved`) BEFORE execution to prevent TOCTOU
/// double-execution and enforces `bot_id` ownership to prevent cross-bot confusion.
pub(crate) async fn resolve_and_execute_queued_approval(
    store: Arc<Mutex<BotStore>>,
    data_dir: &Path,
    request_id: &str,
    expected_bot_id: &str,
    decision: ApprovalDecision,
    cancel: CancellationToken,
    expected: QueuedApproval,
) -> Result<ResolveQueuedApprovalResponse, CoreError> {
    validate_request_id(request_id)?;
    validate_bot_id(expected_bot_id)?;

    let req_id_claim = request_id.to_string();
    let bot_id_claim = expected_bot_id.to_string();
    let claimed = with_store(Arc::clone(&store), move |s| {
        s.claim_checked(&req_id_claim, &bot_id_claim, Some(&expected))
    })
    .await?;

    let bot_id = claimed.bot_id.clone();
    // Always derive tool metadata directly from the validated `tool_call` (never trust raw disk strings).
    let tool_name = claimed.tool_call.name().to_string();
    let args_preview = claimed.tool_call.arguments_preview();
    let risk_level = claimed.tool_call.risk_level();

    if decision == ApprovalDecision::Deny {
        let output = "User denied this queued headless action.".to_string();
        let record = ToolCallRecord {
            id: next_tool_record_id(),
            tool: tool_name.clone(),
            arguments_preview: args_preview,
            risk_level,
            decision: ApprovalOutcome::Denied,
            ok: false,
            output: output.clone(),
        };
        log_audit_async(&store, &bot_id, &record, "denied").await?;

        let req_id_upd = request_id.to_string();
        let out_clone = output.clone();
        let bot_upd = bot_id.clone();
        let updated = with_store(Arc::clone(&store), move |s| {
            let msg = ChatMessage::with_tools(
                ChatRole::Assistant,
                format!("Denied queued routine action `{tool_name}`."),
                None,
                None,
                vec![record],
            );
            s.append_message(&bot_upd, &msg)?;
            s.update_queued_approval(&req_id_upd, QueuedApprovalStatus::Denied, Some(out_clone))
        })
        .await?;

        return Ok(ResolveQueuedApprovalResponse {
            approval: updated,
            executed: false,
            output,
        });
    }

    // Re-check fresh permissions from disk before executing an approved queued action.
    let bot_perm_id = bot_id.clone();
    let (fresh_perms, target) = with_store(Arc::clone(&store), move |s| {
        s.runtime_bot(&bot_perm_id)?
            .config
            .map(|c| (c.permissions, c.execution_target))
            .ok_or_else(|| CoreError::Validation("Bot config.json is invalid".to_string()))
    })
    .await?;

    let policy = if claimed.sandbox != fresh_perms.sandbox
        || claimed.execution_target.is_some_and(|t| t != target)
    {
        PolicyVerdict::Deny { reason: "Execution environment changed. Run again.".into() }
    } else {
        evaluate_tool_policy(&claimed.tool_call, &fresh_perms, false)
    };
    if let PolicyVerdict::Deny { reason } = policy {
        let record = ToolCallRecord {
            id: next_tool_record_id(),
            tool: tool_name,
            arguments_preview: args_preview,
            risk_level,
            decision: ApprovalOutcome::Blocked,
            ok: false,
            output: reason.clone(),
        };
        log_audit_async(&store, &bot_id, &record, "blocked").await?;

        let req_id_upd = request_id.to_string();
        let reason_clone = reason.clone();
        let updated = with_store(Arc::clone(&store), move |s| {
            s.update_queued_approval(
                &req_id_upd,
                QueuedApprovalStatus::Failed,
                Some(reason_clone),
            )
        })
        .await?;

        return Ok(ResolveQueuedApprovalResponse {
            approval: updated,
            executed: false,
            output: reason,
        });
    }

    let allowed_root = fresh_perms
        .allowed_root
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let exec_res = match &claimed.tool_call {
        call if fresh_perms.sandbox && crate::sandbox::handles(call) => {
            crate::sandbox::execute(data_dir, &bot_id, call, cancel).await
        }
        crate::ToolCall::RunCommand { command } => {
            execute_command_tool(command, allowed_root.as_deref(), Some(data_dir), cancel).await
        }
        crate::ToolCall::WebSearch { query, max_results } => {
            let tavily_key = std::env::var("TAVILY_API_KEY")
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty());
            crate::execute_web_search(query, *max_results, tavily_key.as_deref(), cancel.clone())
                .await
        }
        crate::ToolCall::WebFetch { url, max_chars } => {
            crate::execute_web_fetch(url, *max_chars, cancel.clone()).await
        }
        crate::ToolCall::WebBrowse {
            url,
            wait_ms,
            max_chars,
        } => crate::execute_web_browse(url, *wait_ms, *max_chars, cancel.clone()).await,
        _ => {
            let call_clone = claimed.tool_call.clone();
            let bot_exec = bot_id.clone();
            let data_dir_exec = data_dir.to_path_buf();
            let cancel_exec = cancel.clone();
            with_store(Arc::clone(&store), move |s| {
                execute_sync_tool(
                    &call_clone,
                    allowed_root.as_deref(),
                    Some(data_dir_exec.as_path()),
                    &bot_exec,
                    s,
                    &cancel_exec,
                )
            })
            .await
        }
    };

    let (ok, output_text) = match exec_res {
        Ok(out) => (true, out),
        Err(err) => (false, err.to_string()),
    };

    let record = ToolCallRecord {
        id: next_tool_record_id(),
        tool: tool_name.clone(),
        arguments_preview: args_preview,
        risk_level,
        decision: ApprovalOutcome::ApprovedOnce,
        ok,
        output: truncate_output(&output_text),
    };
    log_audit_async(
        &store,
        &bot_id,
        &record,
        if ok { "success" } else { "error" },
    )
    .await?;

    let next_status = if ok {
        QueuedApprovalStatus::Executed
    } else {
        QueuedApprovalStatus::Failed
    };
    let req_id_upd = request_id.to_string();
    let bot_upd = bot_id.clone();
    let out_for_store = truncate_output(&output_text);
    let summary = if ok {
        format!("Executed approved routine action `{tool_name}`.")
    } else {
        format!("Approved routine action `{tool_name}` failed: {output_text}")
    };

    let updated = with_store(Arc::clone(&store), move |s| {
        let msg = ChatMessage::with_tools(ChatRole::Assistant, summary, None, None, vec![record]);
        s.append_message(&bot_upd, &msg)?;
        s.update_queued_approval(&req_id_upd, next_status, Some(out_for_store))
    })
    .await?;

    Ok(ResolveQueuedApprovalResponse {
        approval: updated,
        executed: ok,
        output: output_text,
    })
}
