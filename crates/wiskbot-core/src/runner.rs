use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::run_state::Progress;
use crate::scheduler::{with_store, Scheduler};
use crate::{
    builtin_tool_specs, evaluate_tool_policy, execute_command_tool, execute_sync_tool,
    now_rfc3339, parse_tool_call_from_response, prepare_context_messages,
    resolve_model_route, resolve_provider_request, stream_chat_turn,
    validate_bot_id, validate_request_id, ApprovalDecision, ApprovalOutcome, AuditEntry, BotStore,
    ChatMessage, ChatRole, CoreError, ExecutionTarget, PinnedModelRoute, PolicyVerdict,
    ProviderMessage, ProviderRequestConfig, QueuedApproval, QueuedApprovalStatus,
    ResolveQueuedApprovalResponse, RoutineConfig, ToolCall, ToolCallRecord, ToolRiskLevel,
    TriggerRunResponse,
};
use tokio_util::sync::CancellationToken;

pub(crate) const MAX_HEADLESS_TOOL_TURNS: usize = 12;
pub(crate) const MAX_PARALLEL_TOOL_CALLS_PER_TURN: usize = 8;
const MAX_HISTORY_OUTPUT_CHARS: usize = 16_384;

static DAEMON_TOOL_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_tool_record_id() -> String {
    let seq = DAEMON_TOOL_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    format!("dtool_{pid}_{seq}")
}

/// Returns `true` if a tool name attempts to schedule or trigger routines (blocked inside
/// scheduled routine runs to prevent self-scheduling recursion).
pub(crate) fn is_self_scheduling_tool(raw_name: &str) -> bool {
    let base = raw_name
        .trim()
        .rsplit_once([':', '.'])
        .map(|(_, s)| s)
        .unwrap_or(raw_name.trim())
        .to_ascii_lowercase();
    let tail = if let Some((_, mcp_tool)) = crate::mcp::parse_mcp_qualified_name(&base) {
        mcp_tool
    } else {
        base.as_str()
    };
    matches!(
        tail,
        "schedule_routine"
            | "create_routine"
            | "update_routine"
            | "trigger_routine"
            | "run_routine"
            | "trigger_run"
            | "schedule_task"
            | "schedule_job"
            | "update_schedule"
            | "create_schedule"
            | "add_cron"
            | "set_cron"
    ) || tail.starts_with("schedule_")
        || tail.starts_with("routine_")
        || tail.starts_with("cron_")
        || tail.ends_with("_routine")
        || tail.ends_with("_schedule")
}

fn truncate_output(data_dir: &Path, tool_name: &str, text: &str) -> String {
    let effective = if text.len() > crate::tools::TOOL_OUTPUT_SPILL_THRESHOLD_BYTES {
        crate::tools::truncate_or_spill_tool_output(
            Some(data_dir),
            tool_name,
            text,
            crate::tools::TOOL_OUTPUT_SPILL_THRESHOLD_BYTES,
        )
        .text
    } else {
        text.to_string()
    };
    let total = effective.chars().count();
    if total <= MAX_HISTORY_OUTPUT_CHARS {
        return effective;
    }
    let prefix: String = effective.chars().take(MAX_HISTORY_OUTPUT_CHARS).collect();
    format!("{prefix}\n\n[Truncated at {MAX_HISTORY_OUTPUT_CHARS} chars]")
}

fn resolve_tavily_key_with_override(
    host: Option<&Scheduler>,
    tavily_api_key: Option<&str>,
) -> Option<String> {
    if let Some(explicit) = tavily_api_key.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(explicit.to_string());
    }
    if let Some(scheduler) = host {
        return scheduler.resolve_tavily_secret();
    }
    std::env::var("TAVILY_API_KEY")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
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

    let existing_pinned = progress.pinned_route.clone();
    let cfg_for_route = cfg.clone();
    let data_dir_for_route = data_dir.clone();
    let target = host.target;
    let pinned_route = tokio::task::spawn_blocking(move || {
        resolve_model_route(
            &data_dir_for_route,
            &cfg_for_route,
            target,
            None,
            existing_pinned.as_ref(),
        )
    })
    .await
    .map_err(|e| CoreError::Validation(format!("Model route resolution failed: {e}")))??;

    // Persist the non-secret route BEFORE the first provider request so retries & approval resumes
    // stay pinned even if workspace defaults change mid-run.
    if progress.pinned_route.as_ref() != Some(&pinned_route) {
        progress.pinned_route = Some(pinned_route.clone());
        if let Some(r) = routine.as_ref() {
            host.persist(&bot_id, r.id.clone(), progress.clone()).await?;
        }
    }

    let route_for_secret = pinned_route.clone();
    let temp = cfg.model.temperature;
    let req_cfg = tokio::task::spawn_blocking(move || {
        resolve_provider_request(&route_for_secret, temp, target, secret)
    })
    .await
    .map_err(|e| CoreError::Validation(format!("Credential lookup task failed: {e}")))??;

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

    let base_prepared_len = prepared.messages.len();
    let mut conversation_messages: Vec<ProviderMessage> = prepared.messages;
    let mut collected_tools: Vec<ToolCallRecord> = Vec::new();
    let mut queued_approvals: Vec<QueuedApproval> = Vec::new();
    let mut final_text = String::new();
    let mut status_label = "failed".to_string();
    let mut user_msg_persisted = resume.is_some();
    let mut nudged_missing_files = false;
    if let Some(result) = resume {
        // Restore prior pre-approval tool/assistant context (strictly bounded).
        if !progress.resume_context.is_empty() {
            conversation_messages.extend(progress.resume_context.clone());
        }
        let instruction = "Continue the original routine. Do not repeat the action.";
        conversation_messages.push(ProviderMessage::text(
            ChatRole::User,
            format!("[Approved Tool Result] {result}\n{instruction}"),
        ));
    }

    let tool_specs = builtin_tool_specs(&cfg.permissions);
    let user_prompt_for_verify = user_msg.content.clone();

    if req_cfg.api_format == Some(crate::providers::ProviderApiFormat::Acp)
        || crate::acp::is_acp_provider(&req_cfg.provider)
    {
        let ov = crate::provider_store::ProviderStore::new(data_dir.clone())
            .acp_agent_override(&req_cfg.provider)?;
        let ws_root = match cfg
            .permissions
            .allowed_root
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(r) => crate::tools::verify_workspace_root_with_data_dir(r, Some(&data_dir))?,
            None => data_dir.join("bots").join(&bot_id),
        };
        let acp_res = crate::acp::run_acp_prompt(
            &req_cfg.provider,
            ov.as_ref(),
            &ws_root,
            &cfg.permissions,
            &conversation_messages,
            cancel.clone(),
            &crate::acp::HeadlessAcpCallbacks::default(),
        )
        .await?;
        if !user_msg_persisted {
            let bot_for_append = bot_id.clone();
            let msg_clone = user_msg.clone();
            with_store(Arc::clone(&store), move |s| {
                s.append_message(&bot_for_append, &msg_clone)
            })
            .await?;
            user_msg_persisted = true;
        }
        collected_tools.extend(acp_res.tool_records);
        let verified_reply = acp_res.text;
        let bot_id_chk = bot_id.clone();
        let reply_chk = verified_reply.clone();
        let prompt_chk = user_prompt_for_verify.clone();
        let tools_chk = collected_tools.clone();
        let missing = with_store(Arc::clone(&store), move |s| {
            Ok(crate::deliverables::missing_claimed_deliverables(
                s,
                &bot_id_chk,
                &reply_chk,
                &prompt_chk,
                &tools_chk,
            ))
        })
        .await
        .unwrap_or_default();
        if !missing.is_empty() {
            let note = format!(
                "Verification warning: referenced deliverable file(s) not found on disk: {}.",
                missing.join(", ")
            );
            progress.missing_deliverables = missing;
            progress.verification_note = Some(note.clone());
            final_text = format!("{verified_reply}\n\n_{note}_");
        } else {
            progress.missing_deliverables.clear();
            progress.verification_note = None;
            final_text = verified_reply;
        }
        status_label = "completed".into();
        let _ = user_msg_persisted;
        // Skip the HTTP tool loop below; proceed directly to persistence.
        progress.remaining_tool_turns = 0;
    }

    let skip_http_loop = status_label == "completed";
    for turn in MAX_HEADLESS_TOOL_TURNS - progress.remaining_tool_turns..MAX_HEADLESS_TOOL_TURNS {
        if skip_http_loop {
            break;
        }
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
        let native_calls = stream_res.tool_calls;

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

        // Build a bounded list of candidate tool calls for this turn (all parallel native calls,
        // or a single fenced ```wiskbot_tool``` block when the model didn't emit native calls).
        enum TurnToolItem {
            Parsed(ToolCall),
            Invalid { raw_name: String, err: CoreError },
            SelfScheduleBlocked { raw_name: String },
        }

        let mut turn_items: Vec<TurnToolItem> = Vec::new();
        let mut turn_preamble = turn_output.clone();
        let mut dropped_overflow: usize = 0;

        if !native_calls.is_empty() {
            if native_calls.len() > MAX_PARALLEL_TOOL_CALLS_PER_TURN {
                dropped_overflow = native_calls.len() - MAX_PARALLEL_TOOL_CALLS_PER_TURN;
            }
            for native in native_calls.into_iter().take(MAX_PARALLEL_TOOL_CALLS_PER_TURN) {
                if routine.is_some() && is_self_scheduling_tool(&native.name) {
                    turn_items.push(TurnToolItem::SelfScheduleBlocked {
                        raw_name: native.name,
                    });
                    continue;
                }
                match ToolCall::from_native(&native.name, native.arguments) {
                    Ok(call) => {
                        let mcp_self_sched = matches!(
                            &call,
                            ToolCall::McpCall { tool_name, .. } if routine.is_some() && is_self_scheduling_tool(tool_name)
                        );
                        if mcp_self_sched {
                            turn_items.push(TurnToolItem::SelfScheduleBlocked {
                                raw_name: native.name,
                            });
                        } else {
                            turn_items.push(TurnToolItem::Parsed(call));
                        }
                    }
                    Err(err) => turn_items.push(TurnToolItem::Invalid {
                        raw_name: native.name,
                        err,
                    }),
                }
            }
        } else {
            match parse_tool_call_from_response(&turn_output) {
                Ok(None) => {
                    let bot_verify = bot_id.clone();
                    let reply_verify = turn_output.clone();
                    let prompt_verify = user_prompt_for_verify.clone();
                    let tools_verify = collected_tools.clone();
                    let missing = with_store(Arc::clone(&store), move |s| {
                        Ok(crate::deliverables::missing_claimed_deliverables(
                            s,
                            &bot_verify,
                            &reply_verify,
                            &prompt_verify,
                            &tools_verify,
                        ))
                    })
                    .await
                    .unwrap_or_default();
                    if !missing.is_empty() && !nudged_missing_files && turn + 1 < MAX_HEADLESS_TOOL_TURNS {
                        nudged_missing_files = true;
                        let missing_list = missing
                            .iter()
                            .map(|p| format!("`{p}`"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        conversation_messages.push(ProviderMessage::text(
                            ChatRole::Assistant,
                            turn_output,
                        ));
                        conversation_messages.push(ProviderMessage::text(
                            ChatRole::User,
                            format!(
                                "[System check] You referenced {missing_list} in your reply, but those file(s) do not exist on disk yet. Call `write_file` now to create each missing file before answering, or correct your reply to list only files that were actually written."
                            ),
                        ));
                        continue;
                    }
                    status_label = "completed".into();
                    if !missing.is_empty() {
                        let note = format!(
                            "Verification warning: referenced deliverable file(s) not found on disk: {}.",
                            missing.join(", ")
                        );
                        progress.missing_deliverables = missing;
                        progress.verification_note = Some(note.clone());
                        final_text = format!("{turn_output}\n\n_{note}_");
                    } else {
                        progress.missing_deliverables.clear();
                        progress.verification_note = None;
                        final_text = turn_output;
                    }
                    break;
                }
                Ok(Some(parsed)) => {
                    turn_preamble = parsed.preamble;
                    let mcp_self_sched = matches!(
                        &parsed.call,
                        ToolCall::McpCall { tool_name, .. } if routine.is_some() && is_self_scheduling_tool(tool_name)
                    );
                    if mcp_self_sched {
                        turn_items.push(TurnToolItem::SelfScheduleBlocked {
                            raw_name: parsed.call.name().to_string(),
                        });
                    } else {
                        turn_items.push(TurnToolItem::Parsed(parsed.call));
                    }
                }
                Err(err) => {
                    turn_items.push(TurnToolItem::Invalid {
                        raw_name: "invalid_tool_call".to_string(),
                        err,
                    });
                }
            }
        }

        let mut turn_feedback: Vec<String> = Vec::new();
        let mut paused_for_approval = false;
        let mut paused_tool_names: Vec<String> = Vec::new();
        let mut deferred_calls: Vec<String> = Vec::new();

        if dropped_overflow > 0 {
            let msg = format!(
                "Parallel tool call cap reached ({MAX_PARALLEL_TOOL_CALLS_PER_TURN} per turn); {dropped_overflow} excess call(s) were not executed. Continue in the next turn if needed."
            );
            let record = ToolCallRecord {
                id: next_tool_record_id(),
                tool: "parallel_tool_cap".to_string(),
                arguments_preview: format!("{dropped_overflow} excess parallel tool call(s)"),
                risk_level: ToolRiskLevel::Low,
                decision: ApprovalOutcome::Blocked,
                ok: false,
                output: msg.clone(),
            };
            log_audit_async(&store, &bot_id, &record, "blocked").await?;
            collected_tools.push(record);
            turn_feedback.push(format!("[Tool Notice] {msg}"));
        }

        let total_items = turn_items.len();
        for (idx, item) in turn_items.into_iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }

            if paused_for_approval && routine.is_some() {
                let label = match item {
                    TurnToolItem::Parsed(c) => c.name().to_string(),
                    TurnToolItem::Invalid { raw_name, .. }
                    | TurnToolItem::SelfScheduleBlocked { raw_name } => raw_name,
                };
                deferred_calls.push(label);
                continue;
            }

            match item {
                TurnToolItem::SelfScheduleBlocked { raw_name } => {
                    let reason =
                        "Self-scheduling tools are blocked inside scheduled routine runs to prevent recursion."
                            .to_string();
                    let record = ToolCallRecord {
                        id: next_tool_record_id(),
                        tool: raw_name.clone(),
                        arguments_preview: "Self-scheduling blocked inside routine".to_string(),
                        risk_level: ToolRiskLevel::High,
                        decision: ApprovalOutcome::Blocked,
                        ok: false,
                        output: reason.clone(),
                    };
                    log_audit_async(&store, &bot_id, &record, "blocked").await?;
                    collected_tools.push(record);
                    turn_feedback.push(format!("[Tool Blocked: {raw_name}] {reason}"));
                }
                TurnToolItem::Invalid { raw_name, err } => {
                    let record = ToolCallRecord {
                        id: next_tool_record_id(),
                        tool: raw_name,
                        arguments_preview: "Invalid or blocked tool syntax".to_string(),
                        risk_level: ToolRiskLevel::Low,
                        decision: ApprovalOutcome::Blocked,
                        ok: false,
                        output: err.to_string(),
                    };
                    log_audit_async(&store, &bot_id, &record, "blocked").await?;
                    collected_tools.push(record);
                    turn_feedback.push(format!(
                        "[Tool Error] {err}. Please fix the tool call or answer directly."
                    ));
                }
                TurnToolItem::Parsed(call) => {
                    let tool_name = call.name().to_string();
                    let args_preview = call.arguments_preview();
                    let risk_level = call.risk_level();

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
                        return Err(CoreError::Validation(
                            "Execution environment changed. Run again.".into(),
                        ));
                    }

                    match evaluate_tool_policy(&call, &fresh_perms, false) {
                        PolicyVerdict::AutoAllow => {
                            let allowed_root = fresh_perms
                                .allowed_root
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(PathBuf::from);

                            let exec_res = match &call {
                                c if fresh_perms.sandbox && crate::sandbox::handles(c) => {
                                    crate::sandbox::execute(&data_dir, &bot_id, c, cancel.clone())
                                        .await
                                }
                                crate::ToolCall::WebSearch { query, max_results } => {
                                    let tavily_key = resolve_tavily_key_with_override(Some(host), None);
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
                                    crate::execute_web_browse(
                                        url,
                                        *wait_ms,
                                        *max_chars,
                                        cancel.clone(),
                                    )
                                    .await
                                }
                                _ => {
                                    let call_clone = call.clone();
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

                            let bounded_output = truncate_output(&data_dir, &tool_name, &raw_output);
                            let record = ToolCallRecord {
                                id: next_tool_record_id(),
                                tool: tool_name.clone(),
                                arguments_preview: args_preview,
                                risk_level,
                                decision: ApprovalOutcome::AutoAllowed,
                                ok,
                                output: bounded_output.clone(),
                            };
                            log_audit_async(
                                &store,
                                &bot_id,
                                &record,
                                if ok { "success" } else { "error" },
                            )
                            .await?;
                            collected_tools.push(record);
                            turn_feedback.push(format!(
                                "[Tool Result: {tool_name} ({})]\n{bounded_output}",
                                if ok { "success" } else { "error" }
                            ));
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
                            turn_feedback.push(format!("[Tool Blocked: {tool_name}] {reason}"));
                        }
                        PolicyVerdict::RequireApproval { .. } => {
                            // Safety first: NEVER execute gated actions headlessly.
                            let mut queued = QueuedApproval::new(
                                bot_id.clone(),
                                routine_id.clone(),
                                routine_name.clone(),
                                call.clone(),
                            );
                            if let Some(r) = routine.as_ref() {
                                progress.context_tag =
                                    Some(crate::scheduler::context_tag(&bot, r, &call, &pinned_route)?);
                            }
                            queued.trigger = Some(progress.trigger);
                            queued.execution_target = Some(host.target);
                            queued.sandbox = fresh_perms.sandbox;
                            queued.pinned_route = Some(pinned_route.clone());
                            queued.run_id = routine_id.as_ref().and(progress.run_id.clone());
                            if progress.pending_approval_id.is_none() {
                                progress.pending_approval_id = Some(queued.request_id.clone());
                            }
                            let saved_queued =
                                with_store(Arc::clone(&store), move |s| s.enqueue_approval(queued))
                                    .await?;

                            // Fix crash window (B3): persist `AwaitingApproval` linkage immediately
                            // after `pending_approvals.json` write, before appending pause message.
                            if let Some(ref rid) = routine_id {
                                let resume_snapshot = conversation_messages
                                    .get(base_prepared_len..)
                                    .unwrap_or(&[])
                                    .to_vec();
                                progress.resume_context =
                                    crate::workflows::bound_resume_context(resume_snapshot);
                                progress.status = crate::run_state::Status::AwaitingApproval;
                                let _ = host.persist(&bot_id, rid.clone(), progress.clone()).await;
                            }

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
                            log_audit_async(&store, &bot_id, &record, "queued_for_approval")
                                .await?;
                            collected_tools.push(record);
                            queued_approvals.push(saved_queued);
                            paused_tool_names.push(tool_name);
                            paused_for_approval = true;

                            if routine.is_some() && idx + 1 < total_items {
                                // Remaining items in this batch will be captured as `deferred_calls`
                                // on subsequent iterations so they are explicitly surfaced.
                                continue;
                            }
                        }
                    }
                }
            }
        }

        if paused_for_approval {
            status_label = "awaiting_approval".to_string();
            let listed = paused_tool_names
                .iter()
                .map(|n| format!("`{n}`"))
                .collect::<Vec<_>>()
                .join(", ");
            let deferred_note = if deferred_calls.is_empty() {
                String::new()
            } else {
                format!(
                    " ({} additional parallel call(s) deferred until approval: {})",
                    deferred_calls.len(),
                    deferred_calls.join(", ")
                )
            };
            final_text = if turn_preamble.is_empty() {
                format!(
                    "Routine paused: {listed} requires your explicit approval in WiskBot Desktop.{deferred_note}"
                )
            } else {
                format!(
                    "{turn_preamble}\n\n_Routine paused: {listed} is queued for your approval.{deferred_note}_"
                )
            };
            break;
        }

        conversation_messages.push(ProviderMessage::text(ChatRole::Assistant, turn_output));
        conversation_messages.push(ProviderMessage::text(
            ChatRole::User,
            turn_feedback.join("\n\n"),
        ));

        if turn == MAX_HEADLESS_TOOL_TURNS - 1 {
            final_text = format!(
                "Reached the headless per-run tool limit ({MAX_HEADLESS_TOOL_TURNS})."
            );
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
    if status_label != "awaiting_approval" {
        progress.resume_context.clear();
    } else if let Some(ref rid) = routine_id {
        let _ = host.persist(&bot_id, rid.clone(), progress.clone()).await;
    }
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

fn append_approval_outcome_message(
    s: &BotStore,
    bot_id: &str,
    room_id: Option<&str>,
    workflow_key: Option<&str>,
    request_id: &str,
    mut msg: ChatMessage,
) -> Result<(), CoreError> {
    if let Some(rid) = room_id {
        let (_, dir) = s.read_room(rid)?;
        let det_id = match workflow_key {
            Some(wk) => format!("{wk}_tool_{request_id}"),
            None => format!("tool_{request_id}"),
        };
        if !BotStore::load_history_at(&dir)?
            .iter()
            .any(|m| m.id == det_id)
        {
            msg.id = det_id;
            msg.room_bot_id = Some(bot_id.to_string());
            BotStore::append_history_at(&dir, &msg)?;
        }
        return Ok(());
    }
    s.append_message(bot_id, &msg)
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
    tavily_api_key: Option<&str>,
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
    let room_id = claimed.room_id.clone();
    let wf_key = claimed.workflow_key.clone();
    // Always derive tool metadata directly from the validated `tool_call` (never trust raw disk strings).
    let tool_name = claimed.tool_call.name().to_string();
    let args_preview = claimed.tool_call.arguments_preview();
    let risk_level = claimed.tool_call.risk_level();

    if decision == ApprovalDecision::Deny {
        let output = if room_id.is_some() {
            "User denied this queued workflow action.".to_string()
        } else {
            "User denied this queued headless action.".to_string()
        };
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
        let room_id_upd = room_id.clone();
        let wf_key_upd = wf_key.clone();
        let summary = if room_id.is_some() {
            format!("Denied workflow action `{tool_name}`.")
        } else {
            format!("Denied queued routine action `{tool_name}`.")
        };
        let updated = with_store(Arc::clone(&store), move |s| {
            let msg = ChatMessage::with_tools(
                ChatRole::Assistant,
                summary,
                None,
                None,
                vec![record],
            );
            append_approval_outcome_message(
                s,
                &bot_upd,
                room_id_upd.as_deref(),
                wf_key_upd.as_deref(),
                &req_id_upd,
                msg,
            )?;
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
        let base = evaluate_tool_policy(&claimed.tool_call, &fresh_perms, false);
        if claimed.room_id.is_some() {
            crate::rooms::room_policy(&claimed.tool_call, base)
        } else {
            base
        }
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
            let tavily_key = resolve_tavily_key_with_override(None, tavily_api_key);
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

    let bounded_output = truncate_output(data_dir, &tool_name, &output_text);
    let record = ToolCallRecord {
        id: next_tool_record_id(),
        tool: tool_name.clone(),
        arguments_preview: args_preview,
        risk_level,
        decision: ApprovalOutcome::ApprovedOnce,
        ok,
        output: bounded_output.clone(),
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
    let room_id_upd = room_id;
    let wf_key_upd = wf_key;
    let out_for_store = bounded_output;
    let scope_label = if room_id_upd.is_some() {
        "workflow"
    } else {
        "routine"
    };
    let summary = if ok {
        format!("Executed approved {scope_label} action `{tool_name}`.")
    } else {
        format!("Approved {scope_label} action `{tool_name}` failed: {output_text}")
    };

    let updated = with_store(Arc::clone(&store), move |s| {
        let msg = ChatMessage::with_tools(ChatRole::Assistant, summary, None, None, vec![record]);
        append_approval_outcome_message(
            s,
            &bot_upd,
            room_id_upd.as_deref(),
            wf_key_upd.as_deref(),
            &req_id_upd,
            msg,
        )?;
        s.update_queued_approval(&req_id_upd, next_status, Some(out_for_store))
    })
    .await?;

    Ok(ResolveQueuedApprovalResponse {
        approval: updated,
        executed: ok,
        output: output_text,
    })
}

/// Resolves the non-secret route (reusing `existing_pinned` if present) and host credentials.
async fn resolve_provider_request_config(
    data_dir: &Path,
    target: ExecutionTarget,
    secret: fn(&str) -> Result<Option<String>, CoreError>,
    cfg: &crate::BotConfig,
    existing_pinned: Option<&PinnedModelRoute>,
) -> Result<(PinnedModelRoute, ProviderRequestConfig), CoreError> {
    let data_dir_for_route = data_dir.to_path_buf();
    let cfg_for_route = cfg.clone();
    let pinned_clone = existing_pinned.cloned();
    let route = tokio::task::spawn_blocking(move || {
        resolve_model_route(
            &data_dir_for_route,
            &cfg_for_route,
            target,
            None,
            pinned_clone.as_ref(),
        )
    })
    .await
    .map_err(|e| CoreError::Validation(format!("Model route resolution failed: {e}")))??;

    let route_for_secret = route.clone();
    let temp = cfg.model.temperature;
    let req_cfg = tokio::task::spawn_blocking(move || {
        resolve_provider_request(&route_for_secret, temp, target, secret)
    })
    .await
    .map_err(|e| CoreError::Validation(format!("Credential lookup task failed: {e}")))??;

    Ok((route, req_cfg))
}

/// Executes one step of a durable multi-agent room workflow entirely inside Rust.
/// Enforces room isolation (`room_policy`, no `MEMORY.md`, no personal connectors), persistent
/// approvals via `pending_approvals.json`, denied-action repetition blocking, and deliverable verification.
pub(crate) async fn execute_workflow_step(
    host: &Scheduler,
    room_id: String,
    cancel: CancellationToken,
) -> Result<crate::workflows::Status, CoreError> {
    use crate::workflows::{
        is_repeated_denied_call, workflow_context_tag, Status as WfStatus, StepOutcome,
        MAX_TURNS_PER_STEP_DEFAULT,
    };

    let store = host.store.clone();
    let data_dir = host.data_dir.clone();
    let target = host.target;

    let room_id_load = room_id.clone();
    let init = with_store(Arc::clone(&store), move |s| {
        let Some(wf) = s.read_workflow_snapshot(&room_id_load)? else {
            return Ok(None);
        };
        if !wf.runnable() {
            return Ok(Some((None, wf)));
        }
        let Some(member_id) = wf.members.get(wf.current).cloned() else {
            return Ok(Some((None, wf)));
        };
        let bot = s.runtime_bot(&member_id)?;
        let Some(cfg) = bot.config.clone() else {
            return Err(CoreError::Validation(format!(
                "Room member @{member_id} has an invalid config.json."
            )));
        };
        if cfg.execution_target != target {
            return Ok(Some((None, wf)));
        }
        // Single ownership: acquire bot's `.routine.lock` BEFORE room `.turn.lock`.
        let bot_lock = s.try_run_lock(&member_id)?;
        let key = wf.key();
        let mut prompt_msg = ChatMessage::new(ChatRole::User, String::new(), None, None);
        let (room_turn, prepared) = s.begin_workflow_turn(&room_id_load, &key, bot.clone(), &mut prompt_msg)?;
        let fresh_wf = s
            .read_workflow_snapshot(&room_id_load)?
            .ok_or_else(|| CoreError::Validation("Missing workflow.".into()))?;
        Ok(Some((
            Some((bot_lock, room_turn, bot, cfg, prepared, prompt_msg)),
            fresh_wf,
        )))
    })
    .await?;

    let Some((Some((_bot_lock, room_turn, bot, cfg, prepared, prompt_msg)), wf)) = init else {
        return Ok(init
            .map(|(_, w)| w.status)
            .unwrap_or(WfStatus::Completed));
    };

    let bot_id = bot.id.clone();
    let key = wf.key();
    let base_prompt_len = prepared.messages.len();
    let max_step_turns = if wf.step_remaining_turns > 0 {
        wf.step_remaining_turns
    } else {
        MAX_TURNS_PER_STEP_DEFAULT
    };
    let remaining_total = wf.max_total_turns.saturating_sub(wf.turns_used);
    if remaining_total == 0 {
        let store_fail = store.clone();
        let err_msg = "Workflow reached its maximum execution turn limit.".to_string();
        let _ = with_store(store_fail, move |s| {
            let _ = room_turn.finish_workflow_detailed(
                s,
                None,
                WfStatus::Failed,
                StepOutcome {
                    error: Some(err_msg),
                    ..Default::default()
                },
            );
            Ok(())
        })
        .await;
        return Ok(WfStatus::Failed);
    }

    let existing_step_pinned = wf
        .steps
        .get(wf.current)
        .and_then(|s| s.pinned_route.clone());
    let (pinned_route, req_cfg) = match resolve_provider_request_config(
        &data_dir,
        host.target,
        host.secret,
        &cfg,
        existing_step_pinned.as_ref(),
    )
    .await
    {
        Ok(c) => c,
        Err(err) => {
            let reason = err.to_string();
            let _ = with_store(Arc::clone(&store), move |s| {
                let _ = room_turn.finish_workflow_detailed(
                    s,
                    None,
                    WfStatus::Failed,
                    StepOutcome {
                        error: Some(reason),
                        ..Default::default()
                    },
                );
                Ok(())
            })
            .await;
            return Ok(WfStatus::Failed);
        }
    };

    // Persist the step's pinned route BEFORE the first provider request.
    if existing_step_pinned.as_ref() != Some(&pinned_route) {
        let rid_pin = room_id.clone();
        let k_pin = key.clone();
        let r_pin = pinned_route.clone();
        with_store(Arc::clone(&store), move |s| {
            s.checkpoint_workflow_pinned_route(&rid_pin, &k_pin, r_pin)
        })
        .await?;
    }

    // Room workflows never include personal connector tools.
    let tool_specs = builtin_tool_specs(&cfg.permissions);
    let mut conversation_messages: Vec<ProviderMessage> = prepared.messages;
    if !wf.resume_context.is_empty() {
        conversation_messages.extend(wf.resume_context.clone());
    }
    let denied_signatures = wf.denied_signatures.clone();
    let mut turns_this_run: usize = 0;
    let mut tool_calls_this_run: usize = 0;
    let mut nudged_missing_files = false;
    let turn_budget = max_step_turns.min(remaining_total);
    let mut final_text = String::new();
    let mut outcome_status = WfStatus::Failed;
    let mut step_error: Option<String> = None;
    let mut verified_deliverables: Vec<String> = Vec::new();
    let mut missing_deliverables: Vec<String> = Vec::new();
    let mut paused_already_persisted = false;

    if req_cfg.api_format == Some(crate::providers::ProviderApiFormat::Acp)
        || crate::acp::is_acp_provider(&req_cfg.provider)
    {
        let ov = crate::provider_store::ProviderStore::new(data_dir.clone())
            .acp_agent_override(&req_cfg.provider)?;
        let ws_root = match cfg
            .permissions
            .allowed_root
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(r) => crate::tools::verify_workspace_root_with_data_dir(r, Some(&data_dir))?,
            None => data_dir.join("bots").join(&bot_id),
        };
        turns_this_run += 1;
        match crate::acp::run_acp_prompt(
            &req_cfg.provider,
            ov.as_ref(),
            &ws_root,
            &cfg.permissions,
            &conversation_messages,
            cancel.clone(),
            &crate::acp::HeadlessAcpCallbacks::default(),
        )
        .await
        {
            Ok(acp_res) => {
                final_text = acp_res.text;
                outcome_status = WfStatus::Completed;
            }
            Err(CoreError::Cancelled) => {
                let rid = room_id.clone();
                let k = key.clone();
                let _ = with_store(Arc::clone(&store), move |s| {
                    s.mark_workflow_cancelled_step_exit(
                        &rid,
                        &k,
                        Some("Paused on cancellation/exit. Resume when ready.".into()),
                    )
                })
                .await;
                return Ok(WfStatus::Cancelled);
            }
            Err(err) => {
                step_error = Some(err.to_string());
                outcome_status = WfStatus::Failed;
            }
        }
        // Skip HTTP turn loop.
        let mut _acp_done = true;
        if _acp_done {
            let mut reply = ChatMessage::new(
                ChatRole::Assistant,
                if final_text.trim().is_empty() {
                    step_error.clone().unwrap_or_default()
                } else {
                    final_text.clone()
                },
                None,
                None,
            );
            reply.room_bot_id = Some(bot_id.clone());
            reply.model = Some(req_cfg.model_id.clone());
            let store_fin = Arc::clone(&store);
            let outcome = StepOutcome {
                error: step_error,
                turns_used: turns_this_run,
                tool_calls_count: tool_calls_this_run,
                deliverables: verified_deliverables,
                missing_deliverables,
            };
            let mut msg_opt =
                if outcome_status == WfStatus::Completed && !reply.content.trim().is_empty() {
                    Some(reply)
                } else {
                    None
                };
            let _ = with_store(store_fin, move |s| {
                room_turn.finish_workflow_detailed(s, msg_opt.as_mut(), outcome_status, outcome)
            })
            .await?;
            return Ok(outcome_status);
        }
    }

    for turn_idx in 0..turn_budget {
        if cancel.is_cancelled() {
            let rid = room_id.clone();
            let k = key.clone();
            let _ = with_store(Arc::clone(&store), move |s| {
                s.mark_workflow_cancelled_step_exit(
                    &rid,
                    &k,
                    Some("Paused on cancellation/exit. Resume when ready.".into()),
                )
            })
            .await;
            return Ok(WfStatus::Cancelled);
        }

        turns_this_run += 1;
        let stream_res = match stream_chat_turn(
            &req_cfg,
            &conversation_messages,
            &tool_specs,
            cancel.clone(),
            |_| {},
        )
        .await
        {
            Ok(res) => res,
            Err(CoreError::Cancelled) => {
                let rid = room_id.clone();
                let k = key.clone();
                let _ = with_store(Arc::clone(&store), move |s| {
                    s.mark_workflow_cancelled_step_exit(
                        &rid,
                        &k,
                        Some("Paused on cancellation/exit. Resume when ready.".into()),
                    )
                })
                .await;
                return Ok(WfStatus::Cancelled);
            }
            Err(err) => {
                step_error = Some(err.to_string());
                outcome_status = WfStatus::Failed;
                break;
            }
        };

        let turn_output = stream_res.text;
        let native_calls = stream_res.tool_calls;

        // Parse first tool call (native or fenced); room workflows gate EVERY tool individually.
        let candidate: Result<Option<(ToolCall, String)>, String> = if let Some(native) =
            native_calls.into_iter().next()
        {
            if is_self_scheduling_tool(&native.name) {
                Err("Self-scheduling tools are blocked inside room workflows.".into())
            } else {
                ToolCall::from_native(&native.name, native.arguments)
                    .map(|c| Some((c, turn_output.clone())))
                    .map_err(|e| e.to_string())
            }
        } else {
            match parse_tool_call_from_response(&turn_output) {
                Ok(None) => Ok(None),
                Ok(Some(parsed)) => Ok(Some((parsed.call, parsed.preamble))),
                Err(e) => Err(e.to_string()),
            }
        };

        match candidate {
            Err(reason) => {
                tool_calls_this_run += 1;
                conversation_messages.push(ProviderMessage::text(ChatRole::Assistant, turn_output));
                conversation_messages.push(ProviderMessage::text(
                    ChatRole::User,
                    format!("[Tool Error] {reason}. Fix the call or answer directly."),
                ));
                if turn_idx + 1 == turn_budget {
                    step_error = Some("Workflow step reached its tool turn limit.".into());
                    outcome_status = WfStatus::Failed;
                }
            }
            Ok(None) => {
                // Verify claimed deliverables exist on disk (no silent hallucinated success).
                let cited = crate::deliverables::extract_cited_deliverables(&turn_output);
                let bot_verify = bot_id.clone();
                let reply_verify = turn_output.clone();
                let prompt_verify = prompt_msg.content.clone();
                let has_denials = !denied_signatures.is_empty();
                let (missing, existing) = with_store(Arc::clone(&store), move |s| {
                    let existing: Vec<String> = cited
                        .into_iter()
                        .filter(|p| s.workspace_file(&bot_verify, p).is_ok())
                        .collect();
                    let missing = if has_denials {
                        Vec::new()
                    } else {
                        crate::deliverables::missing_claimed_deliverables(
                            s,
                            &bot_verify,
                            &reply_verify,
                            &prompt_verify,
                            &[],
                        )
                    };
                    Ok((missing, existing))
                })
                .await
                .unwrap_or_default();

                if !missing.is_empty() && !nudged_missing_files && turn_idx + 1 < turn_budget {
                    nudged_missing_files = true;
                    let missing_list = missing
                        .iter()
                        .map(|p| format!("`{p}`"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    conversation_messages.push(ProviderMessage::text(
                        ChatRole::Assistant,
                        turn_output,
                    ));
                    conversation_messages.push(ProviderMessage::text(
                        ChatRole::User,
                        format!(
                            "[System check] You referenced {missing_list}, but those file(s) do not exist on disk yet. Request `write_file` now to create them, or correct your reply."
                        ),
                    ));
                    continue;
                }

                // If a required action was denied and the agent explicitly says it cannot proceed, pause cleanly.
                let lower = turn_output.to_ascii_lowercase();
                if has_denials
                    && (lower.contains("cannot proceed")
                        || lower.contains("unable to proceed")
                        || lower.contains("cannot complete")
                        || lower.contains("denied action is required"))
                {
                    let reason = format!(
                        "Paused because a denied action was needed to continue. {}",
                        turn_output.chars().take(240).collect::<String>()
                    );
                    let rid = room_id.clone();
                    let k = key.clone();
                    let _ = with_store(Arc::clone(&store), move |s| {
                        s.checkpoint_workflow_pause(
                            &rid,
                            &k,
                            reason,
                            turns_this_run,
                            tool_calls_this_run,
                        )
                    })
                    .await;
                    paused_already_persisted = true;
                    outcome_status = WfStatus::Paused;
                    break;
                }

                verified_deliverables = existing;
                if !missing.is_empty() {
                    let note = format!(
                        "Verification warning: referenced deliverable file(s) not found on disk: {}.",
                        missing.join(", ")
                    );
                    missing_deliverables = missing;
                    step_error = Some(note.clone());
                    final_text = format!("{turn_output}\n\n_{note}_");
                } else {
                    final_text = turn_output;
                }
                outcome_status = WfStatus::Completed;
                break;
            }
            Ok(Some((call, preamble))) => {
                tool_calls_this_run += 1;
                let tool_name = call.name().to_string();
                let args_preview = call.arguments_preview();
                let risk_level = call.risk_level();

                // Re-read fresh bot permissions before evaluating tool policy.
                let bot_perm_id = bot_id.clone();
                let room_id_perm = room_id.clone();
                let (fresh_bot, fresh_room, fresh_perms) =
                    with_store(Arc::clone(&store), move |s| {
                        let b = s.runtime_bot(&bot_perm_id)?;
                        let perms = b
                            .config
                            .as_ref()
                            .map(|c| c.permissions.clone())
                            .ok_or_else(|| CoreError::Validation("Invalid bot config".into()))?;
                        let (room, _) = s.read_room(&room_id_perm)?;
                        Ok((b, room, perms))
                    })
                    .await?;

                let base_verdict = evaluate_tool_policy(&call, &fresh_perms, false);
                let verdict = crate::rooms::room_policy(&call, base_verdict);

                match verdict {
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
                        conversation_messages
                            .push(ProviderMessage::text(ChatRole::Assistant, turn_output));
                        conversation_messages.push(ProviderMessage::text(
                            ChatRole::User,
                            format!("[Tool Blocked: {tool_name}] {reason}"),
                        ));
                        if turn_idx + 1 == turn_budget {
                            step_error = Some("Workflow step reached its tool turn limit.".into());
                            outcome_status = WfStatus::Failed;
                        }
                    }
                    PolicyVerdict::RequireApproval { .. } | PolicyVerdict::AutoAllow => {
                        // Guard against repeating or bypassing a previously denied action.
                        if is_repeated_denied_call(&denied_signatures, &call) {
                            let reason = format!(
                                "Workflow paused: @{bot_id} attempted to repeat or bypass the denied action `{tool_name}` ({args_preview})."
                            );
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
                            let rid = room_id.clone();
                            let k = key.clone();
                            let reason_save = reason.clone();
                            let _ = with_store(Arc::clone(&store), move |s| {
                                s.checkpoint_workflow_pause(
                                    &rid,
                                    &k,
                                    reason_save,
                                    turns_this_run,
                                    tool_calls_this_run,
                                )
                            })
                            .await;
                            paused_already_persisted = true;
                            outcome_status = WfStatus::Paused;
                            break;
                        }

                        // Persist pending approval FIRST, then checkpoint workflow.json SECOND.
                        let ctx_tag =
                            workflow_context_tag(&fresh_room, &wf, &fresh_bot, &call, &pinned_route)?;
                        let mut queued = QueuedApproval::new(
                            bot_id.clone(),
                            None,
                            Some(format!("Room #{}", fresh_room.name)),
                            call.clone(),
                        );
                        queued.room_id = Some(room_id.clone());
                        queued.workflow_key = Some(key.clone());
                        queued.context_tag = Some(ctx_tag.clone());
                        queued.execution_target = Some(host.target);
                        queued.sandbox = fresh_perms.sandbox;
                        queued.pinned_route = Some(pinned_route.clone());

                        let saved_queued =
                            with_store(Arc::clone(&store), move |s| s.enqueue_approval(queued))
                                .await?;

                        let mut resume_snapshot =
                            conversation_messages[base_prompt_len..].to_vec();
                        resume_snapshot.push(ProviderMessage::text(
                            ChatRole::Assistant,
                            turn_output,
                        ));

                        let rid = room_id.clone();
                        let k = key.clone();
                        let req_id = saved_queued.request_id.clone();
                        let rem_turns = turn_budget.saturating_sub(turn_idx + 1).max(1);
                        let saved_wf = with_store(Arc::clone(&store), move |s| {
                            s.checkpoint_workflow_waiting_approval(
                                &rid,
                                &k,
                                req_id,
                                ctx_tag,
                                resume_snapshot,
                                rem_turns,
                                turns_this_run,
                                tool_calls_this_run,
                            )
                        })
                        .await;
                        if let Err(CoreError::Cancelled) = saved_wf {
                            // Workflow was cancelled mid-pause: immediately invalidate the queued approval.
                            let rid_c = room_id.clone();
                            let wf_id_c = wf.id.clone();
                            let _ = with_store(Arc::clone(&store), move |s| {
                                s.cancel_pending_approvals_for_workflow(&rid_c, &wf_id_c)
                            })
                            .await;
                            return Ok(WfStatus::Cancelled);
                        }
                        saved_wf?;

                        let record = ToolCallRecord {
                            id: next_tool_record_id(),
                            tool: tool_name.clone(),
                            arguments_preview: args_preview,
                            risk_level,
                            decision: ApprovalOutcome::Queued,
                            ok: true,
                            output: format!(
                                "Queued for approval (request_id: {}). Action was not executed.",
                                saved_queued.request_id
                            ),
                        };
                        log_audit_async(&store, &bot_id, &record, "queued_for_approval").await?;

                        // Idempotently append pause message to room transcript.
                        let pause_msg_id = format!("{key}_pause_{}", saved_queued.request_id);
                        let pause_text = if preamble.trim().is_empty() {
                            format!("Workflow paused: `{tool_name}` requires your approval.")
                        } else {
                            format!(
                                "{preamble}\n\n_Workflow paused: `{tool_name}` requires your approval._"
                            )
                        };
                        let rid_msg = room_id.clone();
                        let bot_msg = bot_id.clone();
                        let prov_msg = req_cfg.provider.clone();
                        let mod_msg = req_cfg.model_id.clone();
                        let _ = with_store(Arc::clone(&store), move |s| {
                            let (_, dir) = s.read_room(&rid_msg)?;
                            if !BotStore::load_history_at(&dir)?
                                .iter()
                                .any(|m| m.id == pause_msg_id)
                            {
                                let mut msg = ChatMessage::with_tools(
                                    ChatRole::Assistant,
                                    pause_text,
                                    Some(prov_msg),
                                    Some(mod_msg),
                                    vec![record],
                                );
                                msg.id = pause_msg_id;
                                msg.room_bot_id = Some(bot_msg);
                                BotStore::append_history_at(&dir, &msg)?;
                            }
                            Ok(())
                        })
                        .await;

                        paused_already_persisted = true;
                        outcome_status = WfStatus::WaitingApproval;
                        break;
                    }
                }
            }
        }
    }

    if paused_already_persisted {
        return Ok(outcome_status);
    }

    let provider_finish = req_cfg.provider;
    let model_finish = req_cfg.model_id;
    let outcome = StepOutcome {
        deliverables: verified_deliverables,
        missing_deliverables,
        tool_calls_count: tool_calls_this_run,
        turns_used: turns_this_run,
        error: step_error,
    };
    let rid_final = room_id.clone();
    let res = with_store(Arc::clone(&store), move |s| {
        let mut reply_msg = if outcome_status == WfStatus::Completed && !final_text.trim().is_empty()
        {
            Some(ChatMessage::new(
                ChatRole::Assistant,
                final_text,
                Some(provider_finish),
                Some(model_finish),
            ))
        } else {
            None
        };
        let _ = room_turn.finish_workflow_detailed(s, reply_msg.as_mut(), outcome_status, outcome)?;
        let next_status = s
            .read_workflow_snapshot(&rid_final)?
            .map(|w| w.status)
            .unwrap_or(outcome_status);
        Ok(next_status)
    })
    .await;
    match res {
        Ok(next_status) => Ok(next_status),
        Err(CoreError::Cancelled) => Ok(WfStatus::Cancelled),
        Err(err) => Err(err),
    }
}
