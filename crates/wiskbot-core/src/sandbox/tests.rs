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
