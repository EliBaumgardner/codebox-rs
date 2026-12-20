//! A local first-edit budget changes only eligible outgoing model calls.
mod kernel_support;
use codebox_rig_adapter::config::TurnProfileOverride;
use codebox_rig_adapter::kernel_run::run_on_kernel;
use kernel_support::*;

#[test]
fn edit_reserve_profile_is_opt_in_and_positive() {
    let parse = TurnProfileOverride::from_toml_str;
    assert!(parse("").unwrap().edit_reserve_tokens.is_none());
    for raw in ["0", "-5", "true", "4294967296"] {
        assert!(parse(&format!("edit_reserve_tokens = {raw}")).is_err());
    }
}

#[test]
fn first_edit_budget_respects_policy_history_and_recorded_changes() {
    // Run with a private process environment, never mutate the test runner's.
    if std::env::var_os("CODEBOX_EDIT_TEST_CHILD").is_none() {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg("first_edit_budget_respects_policy_history_and_recorded_changes")
            .env("CODEBOX_EDIT_TEST_CHILD", "1")
            .env("CODEBOX_CONTEXT_WINDOW", "16384")
            .env("CODEBOX_MAX_OUTPUT_TOKENS", "4935")
            .env("CODEBOX_REASONING_EFFORT", "xhigh")
            .env_remove("CODEBOX_EPISODE_TOKENS")
            .env_remove("CODEBOX_REPLY_RESERVE")
            .status()
            .unwrap();
        assert!(child.success());
        return;
    }
    let runtime = runtime();
    for (model_id, write, reserve, expected) in [
        ("coder", true, 565, Some(4370_u64)),
        ("coder", true, 5000, Some(0)),
        ("coder", true, 0, None),
        ("coder", false, 565, None),
        ("other", true, 565, None),
    ] {
        let dir = header_project();
        let path = "Source/Engine.cpp";
        let mut steps = vec![
            call("bad", "read", json!({"path": "absent.h"})),
            call("h", "read", json!({"path": HALF_PATH})),
            call("cpp", "read", json!({"path": path})),
        ];
        if write {
            steps.push(edit("change", path, "    return a;", "    return a + 1;"));
        }
        steps.push(say("Done."));
        let (model, models) = scripted(steps);
        let mut config = HarnessConfig::for_project(&dir);
        config.provider.provider = "openai".into();
        config.provider.base_url = Some("http://127.0.0.1/v1".into());
        config.provider.model = model_id.into();
        if reserve != 0 {
            config.turn_profile_override =
                TurnProfileOverride::from_toml_str(&format!("edit_reserve_tokens = {reserve}"))
                    .unwrap();
        }
        let policy = if write {
            write_policy(&dir)
        } else {
            read_policy(&dir)
        };
        let run = KernelRun {
            config,
            policy,
            flow: None,
            response: None,
            models,
            choice: SCRIPTED.into(),
            session_id: None,
        };
        run_on_kernel(
            run,
            "first-edit",
            "Inspect Engine and add one if permitted",
            None,
            runtime.handle().clone(),
        )
        .unwrap();
        let requests = model.requests();
        assert_eq!(requests.len(), if write { 5 } else { 4 });
        for (i, request) in requests.iter().enumerate() {
            let budget = request
                .additional_params
                .as_ref()
                .and_then(|v| v["reasoning_budget_tokens"].as_u64());
            assert_eq!(
                budget,
                if i == 2 || i == 3 { expected } else { None },
                "{model_id} write={write} request {i}"
            );
            if model_id == "coder" {
                assert_eq!(request.max_tokens, Some(4935));
                assert_eq!(request.options.reasoning, requests[0].options.reasoning);
            }
        }
        assert_eq!(
            fs::read_to_string(dir.join(path))
                .unwrap()
                .contains("return a + 1;"),
            write
        );
    }
}

#[test]
fn explicit_local_effort_survives_rig_catalog_fitting() {
    use codebox_rig_adapter::kernel_models::configured_models;
    use rig_core::completion::{CompletionRequest, Effort};
    let runtime = runtime();
    let mut config = HarnessConfig::for_project(plain_project());
    config.provider.provider = "openai".into();
    config.provider.base_url = Some("http://127.0.0.1:9/v1".into());
    config.provider.api_key = Some("stub".into());
    for model in ["coder", "other"] {
        config.provider.model = model.into();
        let (models, choice) = runtime
            .block_on(configured_models(&config, "test", runtime.handle().clone()))
            .unwrap();
        let connection = models.connect(&choice).unwrap();
        for effort in [Effort::Medium, Effort::XHigh] {
            let mut request = CompletionRequest::new("task");
            let setting = Some(Reasoning::Effort(effort));
            request.options.reasoning = setting;
            connection.spec.fit(&mut request);
            assert_eq!(
                request.options.reasoning,
                if model == "coder" { setting } else { None }
            );
        }
    }
}
