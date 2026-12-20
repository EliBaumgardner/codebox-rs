mod kernel_support;
use codebox_rig_adapter::kernel_run::run_on_kernel;
use kernel_support::*;

#[test]
fn one_correction_checks_the_actual_diff_and_reports_the_recheck() {
    if std::env::var_os("CODEBOX_CORRECTION_TEST").is_none() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "one_correction_checks_the_actual_diff_and_reports_the_recheck",
            ])
            .env("CODEBOX_CORRECTION_TEST", "1")
            .env("CODEBOX_CONTEXT_WINDOW", "16384")
            .env("CODEBOX_REPLY_RESERVE", "4096")
            .env("CODEBOX_EVAL_FINISH_BY", (now + 50).to_string())
            .env("CODEBOX_EVAL_SHELL_FINISH_BY", (now + 110).to_string())
            .env("CODEBOX_EVAL_SHELL_SECONDS", "60")
            .env(
                "CODEBOX_EVAL_CORRECTION_FILES",
                r#"{"editable":["answer.hpp"],"recheck_seconds":2}"#,
            )
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let runtime = runtime();
    for case in [
        "correct",
        "wrong",
        "unrelated",
        "passes",
        "unchanged",
        "readonly",
        "modified_check",
    ] {
        let dir = header_project();
        let trace = dir.join("trace.jsonl");
        fs::write(dir.join("answer.hpp"), "int twice(int n) { return n; }\n").unwrap();
        fs::write(dir.join("check.sh"),"echo run >> checks.log\ng++ -std=c++20 example.cpp -o ./example && ./example || { echo 'wrong result from twice' >&2; exit 1; }\n").unwrap();
        fs::write(
            dir.join("example.cpp"),
            "#include \"answer.hpp\"\nint main(){return twice(3)!=6;}\n",
        )
        .unwrap();
        let mut config = HarnessConfig::for_project(&dir);
        config.provider.provider = "openai".into();
        config.provider.model = "coder".into();
        config.provider.base_url = Some("http://127.0.0.1:9/v1".into());
        let mut turns = vec![call("r", "read", json!({"path":"answer.hpp"}))];
        let bad = "return n + 1;";
        let good = "return n * 2;";
        let mut count = 0;
        if case == "modified_check" {
            turns.push(edit(
                "tamper",
                "check.sh",
                "echo run >> checks.log",
                "echo changed >> checks.log",
            ));
        } else if case != "unchanged" && case != "readonly" {
            turns.push(edit(
                "e1",
                "answer.hpp",
                "return n;",
                if case == "passes" { good } else { bad },
            ));
            count = 1;
            if case != "passes" {
                count = 2;
                turns.push(if case == "unrelated" {
                    call("unsafe", "shell", json!({"command":"touch unexpected"}))
                } else {
                    edit(
                        "e2",
                        "answer.hpp",
                        bad,
                        if case == "correct" {
                            good
                        } else {
                            "return n - 3;"
                        },
                    )
                });
            }
        }
        turns.push(say("Done."));
        let (model, models) = scripted(turns);
        let policy = if case == "readonly" {
            read_policy(&dir)
        } else {
            write_policy(&dir)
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
        let out = run_on_kernel(
            run,
            "correction",
            "Fix twice.",
            Some(trace.clone()),
            runtime.handle().clone(),
        )
        .unwrap();
        let requests = model.requests();
        let log = fs::read_to_string(&trace).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("checks.log"))
                .unwrap_or_default()
                .lines()
                .count(),
            count,
            "{case} {log}"
        );
        assert!(!dir.join("unexpected").exists());
        if case != "modified_check" {
            assert_eq!(log.matches("\"public_check\":true").count(), count);
        }
        if count == 2 {
            let fix = &requests[2];
            assert!(fix.max_tokens > requests[0].max_tokens);
            let sent = serde_json::to_string(&fix.chat_history).unwrap();
            assert!(sent.contains("current_source") && sent.contains("return n + 1;"));
            assert!(log.find("e1").unwrap() < log.find("public_check").unwrap());
            assert_eq!(fix.options.reasoning, Some(Reasoning::Off));
            assert!(
                fix.tools.len() == 2
                    && fix
                        .tools
                        .iter()
                        .all(|t| matches!(t.name.as_str(), "edit" | "write"))
            );
            assert!(
                serde_json::to_string(&fix.chat_history)
                    .unwrap()
                    .contains("wrong result from twice")
            );
            assert!(requests[3].tools.is_empty());
            assert_eq!(requests[3].max_tokens, Some(512));
        } else if case != "modified_check" {
            assert!(
                requests
                    .iter()
                    .all(|r| r.max_tokens <= requests[0].max_tokens)
            );
        }
        let failed = matches!(case, "wrong" | "unrelated" | "modified_check");
        assert_eq!(
            out.response.contains("Public check unresolved"),
            failed,
            "{case}: {} {log}",
            out.response
        );
        if failed {
            assert!(!out.stop_findings.is_empty());
        }
        if case == "correct" || case == "passes" {
            assert!(
                fs::read_to_string(dir.join("answer.hpp"))
                    .unwrap()
                    .contains(good)
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn truncated_prose_has_one_guarded_first_edit_on_the_original_clock() {
    if std::env::var_os("CODEBOX_FOCUS_TEST").is_none() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "truncated_prose_has_one_guarded_first_edit_on_the_original_clock",
            ])
            .env("CODEBOX_FOCUS_TEST", "1")
            .env("CODEBOX_CONTEXT_WINDOW", "16384")
            .env("CODEBOX_REPLY_RESERVE", "4096")
            .env("CODEBOX_REASONING_EFFORT", "xhigh")
            .env("CODEBOX_EVAL_FINISH_BY", (now + 50).to_string())
            .env("CODEBOX_EVAL_SHELL_FINISH_BY", (now + 110).to_string())
            .env("CODEBOX_EVAL_SHELL_SECONDS", "60")
            .env(
                "CODEBOX_EVAL_CORRECTION_FILES",
                r#"{"editable":["answer.hpp"],"recheck_seconds":2}"#,
            )
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let runtime = runtime();
    for case in [
        "fix",
        "twice",
        "decline",
        "normal",
        "readonly",
        "unread",
        "repair",
        "unrelated",
        "landed",
    ] {
        let dir = header_project();
        fs::write(dir.join("answer.hpp"), "int twice(int n) { return n; }\n").unwrap();
        fs::write(
            dir.join("check.sh"),
            "grep -Fq 'return n * 2;' answer.hpp || { echo 'double the input' >&2; exit 1; }\n",
        )
        .unwrap();
        let trace = dir.join("trace.jsonl");
        let mut config = HarnessConfig::for_project(&dir);
        config.provider.provider = "openai".into();
        config.provider.model = "coder".into();
        config.provider.base_url = Some("http://127.0.0.1:9/v1".into());
        config.turn_profile_override.edit_reserve_tokens = std::num::NonZeroU32::new(804);
        let cut = || {
            vec![
                MockStreamEvent::text("abandoned analysis"),
                ended(FinishReason::Length, (3770, 4900)),
            ]
        };
        let mut turns = vec![];
        if case != "unread" {
            turns.push(call("r", "read", json!({"path":"answer.hpp"})));
        }
        if case == "landed" {
            turns.push(edit("fixed", "answer.hpp", "return n;", "return n * 2;"));
        }
        turns.push(if case == "normal" {
            say("There is a blocker.")
        } else {
            cut()
        });
        match case {
            "fix" => turns.extend([
                edit("w", "answer.hpp", "return n;", "return n * 2;"),
                say("Passed."),
            ]),
            "repair" => turns.extend([
                edit("w", "answer.hpp", "return n;", "return n + 2;"),
                edit("fix", "answer.hpp", "return n + 2;", "return n * 2;"),
                say("Corrected."),
            ]),
            "twice" => turns.push(cut()),
            "decline" => turns.push(say("Unable to infer the requirement.")),
            "unrelated" => turns.extend([
                call("x", "write", json!({"path":"other.hpp","content":"bad"})),
                say("Blocked."),
            ]),
            _ => {}
        }
        let expected = turns.len();
        let (model, models) = scripted(turns);
        let policy = if case == "readonly" {
            read_policy(&dir)
        } else {
            write_policy(&dir)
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
        let out = run_on_kernel(
            run,
            "focus",
            "Fix twice.",
            Some(trace.clone()),
            runtime.handle().clone(),
        )
        .unwrap();
        let log = fs::read_to_string(trace).unwrap();
        let r = model.requests();
        assert_eq!(r.len(), expected, "{case}: {log}");
        assert!(!dir.join("other.hpp").exists());
        if matches!(case, "fix" | "repair" | "twice" | "decline" | "unrelated") {
            assert_eq!(log.matches("\"first_edit_retry\":true").count(), 1);
            let view = serde_json::to_string(&r[2].chat_history).unwrap();
            assert!(
                view.contains("[FIRST_EDIT]") && !view.contains("abandoned analysis"),
                "{case} {view}"
            );
            assert_eq!(r[2].tools.len(), 2);
            assert!(r[2].max_tokens <= r[1].max_tokens);
            assert_eq!(
                r[2].additional_params.as_ref().unwrap()["reasoning_budget_tokens"],
                r[2].max_tokens.unwrap() - 804
            );
            assert_eq!(
                log.matches("abandoned analysis").count(),
                if case == "twice" { 2 } else { 1 }
            );
            if case == "repair" {
                assert!(r[3].max_tokens > r[2].max_tokens);
                assert_eq!(
                    r[3].additional_params.as_ref().unwrap()["reasoning_budget_tokens"],
                    r[3].max_tokens.unwrap() - 804
                );
                assert_eq!(r[3].tools.len(), 2);
                assert_eq!(r[3].options.reasoning, r[1].options.reasoning);
            }
            if matches!(case, "fix" | "repair") {
                assert!(r.last().unwrap().tools.is_empty());
                assert!(out.stop_findings.is_empty(), "{log}");
                assert!(
                    fs::read_to_string(dir.join("answer.hpp"))
                        .unwrap()
                        .contains("n * 2")
                );
            } else {
                assert!(!out.stop_findings.is_empty(), "{case}: {log}");
            }
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn direct_local_retry_is_opt_in_and_edits_only_current_reads() {
    let rt = runtime();
    for case in [
        "ok", "off", "readonly", "write", "other", "twice", "no_read", "normal", "shell", "noncode",
    ] {
        let dir = header_project();
        let path = "Source/Engine.cpp";
        let mut cfg = HarnessConfig::for_project(&dir);
        cfg.provider.provider = "openai".into();
        cfg.provider.model = "coder".into();
        cfg.provider.base_url = Some("http://127.0.0.1:9/v1".into());
        if case != "off" {
            cfg.turn_profile_override.edit_reserve_tokens = std::num::NonZeroU32::new(804);
        }
        let cut = || {
            vec![
                MockStreamEvent::text("clipped explanation"),
                ended(FinishReason::Length, (3770, 4900)),
            ]
        };
        let mut steps = Vec::new();
        if case != "no_read" {
            steps.push(call("r", "read", json!({"path":path})));
        }
        steps.push(if case == "normal" {
            say("Blocked.")
        } else {
            cut()
        });
        match case {
            "ok" => steps.extend([
                edit("e", path, "return a;", "return a + 1;"),
                say("Changed."),
            ]),
            "other" => steps.extend([
                edit("e", HALF_PATH, HALF_BODY, "    return value;"),
                say("Blocked."),
            ]),
            "write" => steps.extend([
                call("w", "write", json!({"path":path,"content":"overwritten"})),
                say("Blocked."),
            ]),
            "shell" => steps.extend([
                call("s", "shell", json!({"command":"touch escape"})),
                say("Blocked."),
            ]),
            "twice" => steps.push(cut()),
            _ => {}
        }
        let n = steps.len();
        let (model, models) = scripted(steps);
        let mut policy = if case == "readonly" {
            read_policy(&dir)
        } else {
            write_policy(&dir)
        };
        if case == "noncode" {
            policy.profile.mode = codebox_runtime::TurnMode::Inquiry;
        }
        let run = KernelRun {
            config: cfg,
            policy,
            flow: None,
            response: None,
            models,
            choice: SCRIPTED.into(),
            session_id: None,
        };
        let out = run_on_kernel(
            run,
            "direct",
            "Fix Engine::pick.",
            None,
            rt.handle().clone(),
        )
        .unwrap();
        let req = model.requests();
        assert_eq!(req.len(), n, "{case}: {}", out.response);
        assert_eq!(
            fs::read_to_string(dir.join(path)).unwrap(),
            if case == "ok" {
                ENGINE.replace("return a;", "return a + 1;")
            } else {
                ENGINE.to_string()
            }
        );
        assert_eq!(fs::read_to_string(dir.join(HALF_PATH)).unwrap(), HALF);
        assert!(!dir.join("escape").exists());
        if n > 2 {
            assert_eq!(req[2].tools.len(), 1);
            assert_eq!(req[2].tools[0].name.as_str(), "edit");
            assert_eq!(
                req[2].additional_params.as_ref().unwrap()["reasoning_budget_tokens"],
                4096
            );
            assert_eq!(out.stop_findings.is_empty(), case == "ok", "{case}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}
