mod kernel_support;
use kernel_support::*;

const MARK: &str = "UNIQUE_READ_BODY";
fn read(id: &str) -> Vec<MockStreamEvent> {
    call(id, "read", json!({"path":"notes.txt"}))
}
fn run(enabled: bool, turns: Vec<Vec<MockStreamEvent>>, body: &str) -> Kernel {
    let dir = plain_project();
    fs::write(dir.join("notes.txt"), body).unwrap();
    fs::write(dir.join("alias.txt"), body).unwrap();
    let mut config = HarnessConfig::for_project(&dir);
    config.provider.provider = "openai".into();
    config.turn_profile_override.deduplicate_reads = enabled;
    let mut k = Kernel::configured(config, read_policy(&dir), turns);
    k.turn("Read the requested notes.");
    fs::remove_dir_all(dir).unwrap();
    k
}
fn sent(k: &Kernel, index: usize) -> String {
    serde_json::to_string(&k.model.requests()[index].chat_history).unwrap()
}
fn body() -> String {
    format!("{MARK}\n{}", "line with useful code\n".repeat(20))
}

#[test]
fn keeps_one_copy_and_retains_the_full_transcript() {
    for enabled in [false, true] {
        let k = run(
            enabled,
            vec![read("first"), read("second"), read("third"), say("Done.")],
            &body(),
        );
        assert_eq!(k.said().matches(MARK).count(), 3);
        let end = sent(&k, 3);
        assert_eq!(
            end.matches(MARK).count(),
            if enabled { 1 } else { 3 },
            "{end}"
        );
        assert_eq!(
            end.matches("Same full read").count(),
            if enabled { 2 } else { 0 }
        );
        if enabled {
            // The first copy stays whole so the request up to it is the prefix the provider cached.
            assert!(end.find(MARK) < end.find("Same full read"), "{end}");
        }
        assert_eq!(sent(&k, 1).matches(MARK).count(), 1);
    }
}
#[test]
fn separate_paths_errors_and_ranges_keep_their_text() {
    for middle in [
        call("b", "read", json!({"path":"alias.txt"})),
        call("b", "read", json!({"path":"notes.txt","offset":1})),
        call("b", "read", json!({"path":"missing.txt"})),
    ] {
        let k = run(true, vec![read("a"), middle, say("Done.")], &body());
        assert!(!sent(&k, 2).contains("Same full read"));
    }
}
#[test]
fn skipped_when_cut_or_short() {
    for text in ["short\n".to_string(), body().repeat(150), "x".repeat(2500)] {
        let k = run(true, vec![read("a"), read("b"), say("Done.")], &text);
        assert!(!sent(&k, 2).contains("Same full read"));
    }
}

#[test]
fn every_route_keeps_the_prefix_and_batches_can_repeat_ids() {
    for provider in [
        "codex-cli",
        "agy-cli",
        "claude-cli",
        "gemini-cli",
        "bridge",
        "openai",
        "anthropic",
        "gemini",
    ] {
        let dir = plain_project();
        fs::write(dir.join("notes.txt"), body()).unwrap();
        let mut config = HarnessConfig::for_project(&dir);
        config.provider.provider = provider.into();
        config.turn_profile_override.deduplicate_reads = true;
        let mut k = Kernel::configured(
            config,
            read_policy(&dir),
            vec![read("x"), read("x"), say("Done.")],
        );
        k.turn("Read the requested notes.");
        let final_request = sent(&k, 2);
        assert_eq!(final_request.matches(MARK).count(), 1);
        assert!(final_request.find(MARK) < final_request.find("See earlier full read"));
        assert_eq!(k.said().matches(MARK).count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_new_turn_or_an_edit_does_not_reuse_the_previous_body() {
    let dir = plain_project();
    fs::write(dir.join("notes.txt"), body()).unwrap();
    let mut config = HarnessConfig::for_project(&dir);
    config.turn_profile_override.deduplicate_reads = true;
    let mut k = Kernel::configured(
        config,
        write_policy(&dir),
        vec![
            read("a"),
            say("Read it."),
            read("b"),
            edit("c", "notes.txt", MARK, "NEW_BODY"),
            read("d"),
            say("Done."),
        ],
    );
    k.turn("Read notes.txt.");
    k.turn("Replace the marker in notes.txt.");
    let final_request = sent(&k, 5);
    assert!(!final_request.contains("Same full read"));
    assert!(
        fs::read_to_string(dir.join("notes.txt"))
            .unwrap()
            .contains("NEW_BODY")
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn trace_retains_each_read_and_json_counts_only_outgoing_references() {
    let dir = plain_project();
    fs::write(dir.join("notes.txt"), body()).unwrap();
    let path = dir.join("trace.jsonl");
    let runtime = runtime();
    let (model, models) = scripted(vec![read("a"), read("b"), say("Done.")]);
    let mut config = HarnessConfig::for_project(&dir);
    config.turn_profile_override.deduplicate_reads = true;
    let run = KernelRun {
        config,
        policy: read_policy(&dir),
        flow: None,
        response: None,
        models,
        choice: SCRIPTED.into(),
        session_id: None,
    };
    let output = codebox_rig_adapter::kernel_run::run_on_kernel(
        run,
        "reads",
        "Read notes.txt.",
        Some(path.clone()),
        runtime.handle().clone(),
    )
    .unwrap();
    let payload = serde_json::to_string(&model.requests()[2].chat_history).unwrap();
    assert_eq!(payload.matches(MARK).count(), 1);
    assert_eq!(fs::read_to_string(&path).unwrap().matches(MARK).count(), 2);
    assert_eq!(output.read_savings.references, 1);
    assert!(output.read_savings.bytes_removed > 0);
    fs::remove_dir_all(dir).unwrap();
}
