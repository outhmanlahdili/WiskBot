use super::*;
use crate::{builtin_tool_specs, evaluate_tool_policy_with_task, PolicyVerdict, ToolPermissions};

#[test]
fn optional_and_always_gated() {
    let mut p: ToolPermissions = serde_json::from_str("{}").unwrap();
    assert!(!p.sandbox);
    assert!(serde_json::to_value(&p).unwrap().get("sandbox").is_none());
    p.sandbox = true;
    let specs = builtin_tool_specs(&p);
    for call in [
        ToolCall::WriteFile {
            path: "report.txt".into(),
            content: "ok".into(),
        },
        ToolCall::RunCommand {
            command: "pwd".into(),
        },
    ] {
        assert!(handles(&call));
        assert!(specs.iter().any(|s| s.name == call.name()));
        assert!(matches!(
            evaluate_tool_policy_with_task(&call, &p, true, true),
            PolicyVerdict::RequireApproval {
                allow_session_option: false
            }
        ));
    }
}

#[tokio::test]
async fn no_host_fallback_or_cross_bot_reuse() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let store = crate::BotStore::new(dir.to_owned());
    store.init_and_seed().unwrap();
    assert!(identity(dir, "../code", true).is_err());
    assert_eq!(control(dir, "code", "status").await.unwrap(), "not created");
    assert!(control(dir, "code", "rm").await.is_err());
    let call = ToolCall::WriteFile {
        path: "leak".into(),
        content: "bad".into(),
    };
    assert!(execute(dir, "code", &call, CancellationToken::new())
        .await
        .is_err());
    let name = identity(dir, "code", true).unwrap();
    assert_eq!(identity(dir, "code", false).unwrap(), name);
    assert_ne!(identity(dir, "wisk", true).unwrap(), name);
    fs::write(dir.join("bots/code/sandbox.id"), "--unsafe").unwrap();
    assert!(identity(dir, "code", true).is_err());
}

#[test]
fn sandbox_rel_path_removal_args_and_base64_validation() {
    assert_eq!(validate_sandbox_rel_path("", true).unwrap(), ".");
    assert_eq!(validate_sandbox_rel_path(".", true).unwrap(), ".");
    assert_eq!(
        validate_sandbox_rel_path("reports/2026/summary.md", false).unwrap(),
        "reports/2026/summary.md"
    );
    assert!(validate_sandbox_rel_path("", false).is_err());
    assert!(validate_sandbox_rel_path(".", false).is_err());

    for bad in [
        "../secret",
        "reports/../../etc/passwd",
        "/etc/passwd",
        "\\windows\\system32",
        "C:file.txt",
        "foo\\bar",
        "bad\0name",
        "bad\u{202E}txt",
    ] {
        assert!(
            validate_sandbox_rel_path(bad, true).is_err(),
            "Expected path rejection for {bad:?}"
        );
    }

    let valid_key = "0123456789abcdef0123456789abcdef";
    let valid_name = format!("wisk-code-{valid_key}");
    let valid_cid = "a".repeat(64);
    let (rm_c, rm_v) = validate_removal_args("code", &valid_name, Some(&valid_cid)).unwrap();
    assert_eq!(rm_c, Some(vec!["rm".into(), "-f".into(), valid_cid]));
    assert_eq!(rm_v, vec!["volume".into(), "rm".into(), format!("{valid_name}-work")]);

    // Reject cross-bot prefix, non-hex sandbox.id, and short container ID.
    assert!(validate_removal_args("wisk", &valid_name, None).is_err());
    assert!(validate_removal_args("code", "wisk-code-not32hex", None).is_err());
    assert!(validate_removal_args("code", &valid_name, Some("short")).is_err());

    // Base64 decode roundtrip + invalid rejection.
    assert_eq!(decode_base64("SGVsbG8sIFdvcmxkIQ==").unwrap(), b"Hello, World!");
    assert_eq!(decode_base64("").unwrap(), b"");
    assert!(decode_base64("not!valid").is_err());
    assert!(decode_base64("abc").is_err());
}

#[tokio::test]
async fn remove_bot_resources_is_noop_without_sandbox_id() {
    let temp = tempfile::tempdir().unwrap();
    let store = crate::BotStore::new(temp.path().to_owned());
    store.init_and_seed().unwrap();
    let report = remove_bot_resources(temp.path(), "code").await.unwrap();
    assert_eq!(report.bot_id, "code");
    assert!(report.container_name.is_none());
    assert!(!report.container_removed);
    assert!(!report.volume_removed);
}

#[tokio::test]
#[ignore = "requires a Linux Docker engine and pulls the Python Alpine image"]
async fn docker_isolation_and_persistence() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    crate::BotStore::new(dir.to_owned())
        .init_and_seed()
        .unwrap();
    let test = async {
        for bot in ["code","wisk"] {
            control(dir,bot,"start").await?;
        }
        let cmd = ToolCall::RunCommand{command:
            "test $(id -u) = 65534 && test ! -e /var/run/docker.sock && test ! -e /sys/class/net/eth0 && test -z \"$(ls /work)\" && echo private > result".into()};
        execute(dir,"code",&cmd,CancellationToken::new()).await?;
        control(dir,"code","restart").await?;
        let read = ToolCall::ReadFile{path:"result".into(), start_line:None,end_line:None};
        let content = execute(dir,"code",&read,CancellationToken::new()).await?;
        let other = control(dir,"wisk","files").await?;
        control(dir,"code","stop").await?;
        let stopped = execute(dir,"code",&read,CancellationToken::new()).await.is_err();
        Ok::<_,CoreError>((content,other,stopped))
    }.await;
    for bot in ["code", "wisk"] {
        if let Some(name) = identity(dir, bot, false).unwrap() {
            if let Ok(Some((id, _))) = lookup(&name).await {
                let _ = docker(&["rm", "-f", &id], &[], 30).await;
            }
            let _ = docker(&["volume", "rm", &format!("{name}-work")], &[], 30).await;
        }
    }
    let (content, other, stopped) = test.unwrap();
    assert_eq!(content.trim(), "private");
    assert!(!other.contains("result"));
    assert!(stopped);
}
