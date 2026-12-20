mod kernel_support;
use codebox_rig_adapter::{TurnProfileOverride, kernel_run::run_on_kernel};
use kernel_support::*;
use rig_core::message::ToolChoice;

#[test]
fn required_edit_finishes_only_on_a_current_tool_diff() {
    let rt = runtime();
    for case in [
        "valid",
        "prose",
        "length",
        "refusal",
        "unchanged",
        "reverted",
        "deletion",
        "wrong-path",
        "blocked",
        "readonly",
        "inquiry",
        "other",
    ] {
        let dir = header_project();
        let path = "Source/Engine.cpp";
        let initial = fs::read_to_string(dir.join(path)).unwrap();
        let mut config = HarnessConfig::for_project(&dir);
        config.provider.provider = "openai".into();
        config.provider.model = if case == "other" { "remote" } else { "coder" }.into();
        config.provider.base_url = Some("http://127.0.0.1:9/v1".into());
        config.turn_profile_override = TurnProfileOverride::from_file(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../eval-train/turn_profiles/required-edit.toml"),
        )
        .unwrap();
        let mut policy = if case == "readonly" {
            read_policy(&dir)
        } else {
            write_policy(&dir)
        };
        if case == "inquiry" {
            policy.profile.mode = codebox_runtime::TurnMode::Inquiry;
        }
        let applies = !matches!(case, "readonly" | "inquiry" | "other");
        let mut steps = vec![call("r", "read", json!({"path":path}))];
        let original = "    return a;";
        let fixed = "    return a + 1;";
        match case {
            "prose" => steps.push(say("I am done.")),
            "length" => steps.push(vec![
                MockStreamEvent::text("analysing"),
                ended(FinishReason::Length, (3770, 4900)),
            ]),
            "refusal" => steps.push(edit("bad", path, "not present", fixed)),
            "unchanged" => steps.push(edit("same", path, original, original)),
            "wrong-path" => steps.push(edit("other", HALF_PATH, HALF_BODY, "    return value;")),
            "reverted" => steps.extend([
                edit("x", path, original, fixed),
                edit("undo", path, fixed, original),
            ]),
            "deletion" => steps.push(edit("del", path, "    return a;\n", "")),
            "blocked" => config.turn_profile_override.max_turns = 2,
            _ => {}
        }
        if applies && !matches!(case, "blocked" | "deletion") {
            steps.push(edit("real", path, original, fixed));
        }
        steps.push(say("Done."));
        let n = steps.len();
        let (model, models) = scripted(steps);
        let run = KernelRun {
            config,
            policy,
            flow: None,
            response: None,
            models,
            choice: SCRIPTED.into(),
            session_id: None,
        };
        let trace = dir.join("trace.jsonl");
        let out = run_on_kernel(
            run,
            "required",
            "Fix Engine::pick.",
            Some(trace.clone()),
            rt.handle().clone(),
        )
        .unwrap();
        let r = model.requests();
        let log = fs::read_to_string(trace).unwrap();
        assert_eq!(r.len(), n, "{case}: {log}");
        assert_eq!(
            r[0].tool_choice == Some(ToolChoice::Required),
            applies,
            "{case}"
        );
        assert_eq!(fs::read_to_string(dir.join(HALF_PATH)).unwrap(), HALF);
        if applies {
            assert_eq!(
                r[1].tool_choice,
                Some(ToolChoice::Required),
                "{case}: {log}"
            );
            assert_eq!(
                r[1].tools
                    .iter()
                    .map(|v| v.name.as_str())
                    .collect::<Vec<_>>(),
                ["edit"]
            );
            assert_eq!(
                r[1].tools[0].parameters["properties"]["path"]["enum"],
                json!([dir.join(path)])
            );
            assert_eq!(
                r[1].additional_params.as_ref().unwrap()["reasoning_budget_tokens"],
                4096
            );
            if case == "blocked" {
                assert!(out.response.contains("unfinished"), "{}", out.response);
                assert!(!out.stop_findings.is_empty());
            } else {
                assert_ne!(
                    fs::read_to_string(dir.join(path)).unwrap(),
                    initial,
                    "{case}: {log}"
                );
                assert!(
                    out.stop_findings.is_empty(),
                    "{case}: {} {log}",
                    out.response
                );
                assert_ne!(
                    r.last().unwrap().tool_choice,
                    Some(ToolChoice::Required),
                    "{case}"
                );
                assert_eq!(
                    r[r.len() - 2].tool_choice,
                    Some(ToolChoice::Required),
                    "{case}"
                );
            }
        } else {
            assert_eq!(fs::read_to_string(dir.join(path)).unwrap(), initial);
            assert!(out.stop_findings.is_empty());
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn worker_requests_complete_context_and_enforces_the_repair_scope() {
    if std::env::var_os("CODEBOX_REQUIRED_TEST").is_none() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let status=std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact","worker_requests_complete_context_and_enforces_the_repair_scope"])
            .env("CODEBOX_REQUIRED_TEST","1")
            .env("CODEBOX_CONTEXT_WINDOW","16384")
            .env("CODEBOX_REPLY_RESERVE","4096")
            .env("CODEBOX_EVAL_FINISH_BY",(now+145).to_string())
            .env("CODEBOX_EVAL_SHELL_FINISH_BY",(now+205).to_string())
            .env("CODEBOX_EVAL_SHELL_SECONDS","60")
            .env("CODEBOX_EVAL_CORRECTION_FILES",r#"{"editable":["a.hpp","b.cpp"],"recheck_seconds":2,"support":["example.cpp","check.sh"]}"#)
            .status().unwrap();
        assert!(status.success());
        return;
    }
    let rt = runtime();
    let dir = header_project();
    for (name, body) in [
        ("a.hpp", "int twice(int n);\n"),
        ("b.cpp", "int twice(int n) { return n; }\n"),
        (
            "check.sh",
            "g++ -std=c++20 example.cpp b.cpp -o smoke && ./smoke\n",
        ),
        (
            "example.cpp",
            "#include \"a.hpp\"\nint main() {return twice(8)!=16;}\n",
        ),
    ] {
        fs::write(dir.join(name), body).unwrap();
    }
    let mut config = HarnessConfig::for_project(&dir);
    config.provider.provider = "openai".into();
    config.provider.model = "coder".into();
    config.provider.base_url = Some("http://127.0.0.1:9/v1".into());
    config.turn_profile_override =
        TurnProfileOverride::from_toml_str("require_edit = true\nedit_reserve_tokens = 804")
            .unwrap();
    // Passing examples permit an answer without forcing a cosmetic edit.
    // The only alternative is a guarded source correction, followed by a recheck.
    for refine in [false, true] {
        fs::write(dir.join("b.cpp"), "int twice(int n) { return n; }\n").unwrap();
        let mut review_steps = vec![
            call("header", "read", json!({"path":"a.hpp"})),
            call("body", "read", json!({"path":"b.cpp"})),
            edit("apply", "b.cpp", "return n;", "return n + n;"),
        ];
        if refine {
            review_steps.push(edit("refine", "b.cpp", "return n + n;", "return n * 2;"));
        }
        review_steps.push(say("The public example passed."));
        let (model, models) = scripted(review_steps);
        let run = KernelRun {
            config: config.clone(),
            policy: write_policy(&dir),
            flow: None,
            response: None,
            models,
            choice: SCRIPTED.into(),
            session_id: None,
        };
        let out = run_on_kernel(run, "review", "Fix twice.", None, rt.handle().clone()).unwrap();
        let requests = model.requests();
        assert_eq!(requests.len(), if refine { 5 } else { 4 });
        let review = &requests[3];
        assert_ne!(review.tool_choice, Some(ToolChoice::Required));
        assert_eq!(review.tools.len(), 2);
        assert!(
            review
                .tools
                .iter()
                .all(|t| matches!(t.name.as_str(), "edit" | "write"))
        );
        assert!(
            serde_json::to_string(&review.chat_history)
                .unwrap()
                .contains("return n + n;")
        );
        if refine {
            assert!(requests[4].tools.is_empty());
        }
        assert!(out.stop_findings.is_empty(), "{:?}", out.stop_findings);
    }
    fs::write(dir.join("b.cpp"), "int twice(int n) { return n; }\n").unwrap();
    let (model, models) = scripted(vec![
        call("r1", "read", json!({"path":"a.hpp"})),
        call("r2", "read", json!({"path":"b.cpp"})),
        edit("miss", "/workspace", "a", "a"),
        edit("compiler", "b.cpp", "return n;", "return missing;"),
        edit("first", "b.cpp", "return missing;", "return n + 1;"),
        edit("second", "b.cpp", "return n + 1;", "return n * 2;"),
        say("fixed"),
    ]);
    let run = KernelRun {
        config,
        policy: write_policy(&dir),
        flow: None,
        response: None,
        models,
        choice: SCRIPTED.into(),
        session_id: None,
    };
    let out = run_on_kernel(
        run,
        "required",
        "Fix the doubling implementation.",
        None,
        rt.handle().clone(),
    )
    .unwrap();
    let r = model.requests();
    assert_eq!(r.len(), 7);
    for read in &r[..2] {
        assert_eq!(
            read.additional_params.as_ref().unwrap()["reasoning_budget_tokens"],
            0
        );
    }
    assert_eq!(
        r[1].tools[0].parameters["properties"]["path"]["enum"],
        json!([dir.join("b.cpp")])
    );
    assert!(
        serde_json::to_string(&r[2].chat_history)
            .unwrap()
            .contains("twice(8)")
    );
    assert_eq!(r[2].tools.len(), 1);
    assert_eq!(r[3].tools.len(), 2);
    for req in &r[2..6] {
        assert_eq!(req.tool_choice, Some(ToolChoice::Required));
        assert_eq!(
            req.additional_params.as_ref().unwrap()["reasoning_budget_tokens"],
            req.max_tokens.unwrap() - 804
        );
    }
    assert!(r.last().unwrap().tools.is_empty());
    assert!(out.stop_findings.is_empty(), "{:?}", out.stop_findings);
    assert!(
        fs::read_to_string(dir.join("b.cpp"))
            .unwrap()
            .contains("n * 2")
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn worker_recovers_a_cut_off_edit_with_and_without_a_landed_sibling() {
    if std::env::var_os("CODEBOX_REQUIRED_TEST").is_none() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let status=std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact","worker_recovers_a_cut_off_edit_with_and_without_a_landed_sibling"])
            .env("CODEBOX_REQUIRED_TEST","1")
            .env("CODEBOX_CONTEXT_WINDOW","16384")
            .env("CODEBOX_REPLY_RESERVE","4096")
            .env("CODEBOX_EVAL_FINISH_BY",(now+145).to_string())
            .env("CODEBOX_EVAL_SHELL_FINISH_BY",(now+205).to_string())
            .env("CODEBOX_EVAL_SHELL_SECONDS","60")
            .env("CODEBOX_EVAL_CORRECTION_FILES",r#"{"editable":["a.hpp","b.cpp"],"recheck_seconds":2,"support":["example.cpp","check.sh"]}"#)
            .status().unwrap();
        assert!(status.success());
        return;
    }
    let rt = runtime();
    for partial in [false, true] {
        let dir = header_project();
        for (name, body) in [
            ("a.hpp", "int twice(int n);\n"),
            ("b.cpp", "int twice(int n) { return n; }\n"),
            (
                "check.sh",
                "g++ -std=c++20 example.cpp b.cpp -o smoke && ./smoke\n",
            ),
            (
                "example.cpp",
                "#include \"a.hpp\"\nint main() {return twice(8)!=16;}\n",
            ),
        ] {
            fs::write(dir.join(name), body).unwrap();
        }
        let mut config = HarnessConfig::for_project(&dir);
        config.provider.provider = "openai".into();
        config.provider.model = "coder".into();
        config.provider.base_url = Some("http://127.0.0.1:9/v1".into());
        config.turn_profile_override =
            TurnProfileOverride::from_toml_str("require_edit = true\nedit_reserve_tokens = 804")
                .unwrap();
        let mut interrupted = vec![];
        if partial {
            interrupted.push(MockStreamEvent::tool_call("h", "edit", json!({"path":"a.hpp","edits":[{"old_text":"int twice(int n);","new_text":"int twice(int value);"}]})));
        }
        interrupted.extend([
            MockStreamEvent::tool_call_name_delta("short", "edit"),
            MockStreamEvent::tool_call_arguments_delta("short", r#"{"path":"b.cpp","edits":["#),
            ended(FinishReason::Length, (1582, 1540)),
        ]);
        let (model, models) = scripted(vec![
            call("r1", "read", json!({"path":"a.hpp"})),
            call("r2", "read", json!({"path":"b.cpp"})),
            interrupted,
            edit("complete", "b.cpp", "return n;", "return 2 * n;"),
            say("The example passed."),
        ]);
        let run = KernelRun {
            config,
            policy: write_policy(&dir),
            flow: None,
            response: None,
            models,
            choice: SCRIPTED.into(),
            session_id: None,
        };
        let out = run_on_kernel(run, "required", "Fix twice.", None, rt.handle().clone()).unwrap();
        let requests = model.requests();
        assert_eq!(requests.len(), 5);
        let retry = &requests[3];
        assert_eq!(retry.tool_choice, Some(ToolChoice::Required));
        assert_eq!(
            retry.additional_params.as_ref().unwrap()["reasoning_budget_tokens"],
            0
        );
        assert!(
            retry
                .tools
                .iter()
                .all(|t| matches!(t.name.as_str(), "edit" | "write"))
        );
        assert!(requests[4].tools.is_empty());
        assert!(out.stop_findings.is_empty(), "{:?}", out.stop_findings);
        assert_eq!(
            fs::read_to_string(dir.join("a.hpp"))
                .unwrap()
                .contains("value"),
            partial
        );
        assert!(
            fs::read_to_string(dir.join("b.cpp"))
                .unwrap()
                .contains("2 * n")
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
