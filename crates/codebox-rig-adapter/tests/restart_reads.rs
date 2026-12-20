mod kernel_support;
use codebox_rig_adapter::{config::TurnProfileOverride, kernel_run::run_on_kernel};
use kernel_support::*;

#[test]
fn recovery_uses_only_current_whole_batches() {
    if std::env::var_os("CODEBOX_RESTART_TEST_CHILD").is_none() {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "recovery_uses_only_current_whole_batches"])
            .env("CODEBOX_RESTART_TEST_CHILD", "1")
            .env("CODEBOX_CONTEXT_WINDOW", "16384")
            .env("CODEBOX_REPLY_RESERVE", "4096")
            .env_remove("CODEBOX_EVAL_FINISH_BY")
            .status()
            .unwrap();
        assert!(child.success());
        return;
    }
    let runtime = runtime();
    for case in [
        "valid",
        "off",
        "range",
        "partial_batch",
        "oversize",
        "moved",
        "edited",
    ] {
        let dir = plain_project();
        let body = format!(
            "READ_BODY_MARKER\n{}",
            "word\n".repeat(if case == "oversize" { 3000 } else { 10 })
        );
        fs::write(dir.join("notes.txt"), &body).unwrap();
        fs::create_dir(dir.join("sub")).unwrap();
        let mut config = HarnessConfig::for_project(&dir);
        config.provider.provider = "openai".into();
        config.provider.model = "coder".into();
        config.turn_profile_override = TurnProfileOverride::from_toml_str(&format!(
            "retain_restart_reads = {}",
            case != "off"
        ))
        .unwrap();
        let mut steps = vec![match case {
            "range" => call("r1", "read", json!({"path":"notes.txt","limit":1})),
            "partial_batch" => counted(
                vec![
                    MockStreamEvent::tool_call("r1", "read", json!({"path":"notes.txt"})),
                    MockStreamEvent::tool_call("r2", "read", json!({"path":"missing"})),
                ],
                (100, 20),
            ),
            _ => call("r1", "read", json!({"path":"notes.txt"})),
        }];
        if case == "moved" {
            steps.push(call("cd", "change_directory", json!({"path":"sub"})));
        }
        if case == "edited" {
            steps.push(edit("e", "notes.txt", "READ_BODY_MARKER", "new body"));
        }
        let first = steps.len() + 1;
        steps.extend([cut_off((200, 40)), cut_off((200, 40)), say("Done.")]);
        let (model, models) = scripted(steps);
        let run = KernelRun {
            config,
            policy: write_policy(&dir),
            flow: None,
            response: None,
            models,
            choice: SCRIPTED.into(),
            session_id: None,
        };
        run_on_kernel(
            run,
            "restart",
            "Examine notes.txt",
            None,
            runtime.handle().clone(),
        )
        .unwrap();
        let requests = model.requests();
        assert_eq!(requests.len(), first + 2);
        for r in &requests[first..] {
            let shown = serde_json::to_string(&r.chat_history).unwrap();
            assert_eq!(shown.matches("[CONTEXT_RESTART ").count(), 1);
            assert_eq!(shown.contains("r1"), case == "valid", "{case}: {shown}");
            if case == "valid" {
                assert_eq!(shown.matches("READ_BODY_MARKER").count(), 1);
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
