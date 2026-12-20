//! The terminal front on Rig's view, driven through Rig's test screen: keys typed into the view's input, the
//! frame read back as rows of text.

mod kernel_support;

use codebox_rig_adapter::kernel_run::TraceReport;
use codebox_rig_adapter::kernel_view::{POLICY_ITEM, add_terminal_view, policy_text};
use kernel_support::*;
use rig_harness::host::launcher::Invoked;
use rig_tui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use rig_tui::{KeyInput, PendingInput, StatusItems, TuiTestScreen};

struct View {
    app: App,
    agent: Entity,
    model: MockCompletionModel,
    report: TraceReport,
    _runtime: tokio::runtime::Runtime,
}

impl View {
    /// The view on a kernel whose agent starts under a read-only policy and talks to a scripted model.
    fn new(
        dir: &Path,
        flow: Option<FlowHarness>,
        trace_out: Option<PathBuf>,
        turns: Vec<Vec<MockStreamEvent>>,
    ) -> Self {
        let (model, models) = scripted(turns);
        let runtime = runtime();
        let mut app = App::new();
        app.add_plugins(TaskPoolPlugin::default())
            .init_resource::<Ended>()
            .insert_resource(Invoked::default());
        let run = KernelRun {
            config: HarnessConfig::for_project(dir),
            policy: read_policy(dir),
            flow,
            response: None,
            models,
            choice: SCRIPTED.to_string(),
            session_id: None,
        };
        let report = add_terminal_view(
            &mut app,
            run,
            "view-test",
            trace_out,
            runtime.handle().clone(),
        )
        .unwrap();
        app.add_observer(
            |settled: On<Add<Settled>>, turns: Query<&TurnOutcome>, mut ended: ResMut<Ended>| {
                ended.0.extend(turns.get(settled.entity).cloned());
            },
        );
        app.finish();
        rig_tui::add_view(&mut app);
        app.insert_resource(TuiTestScreen::new(110, 30));
        app.update();
        let agent = {
            let mut agents = app.world_mut().query_filtered::<Entity, With<Agent>>();
            agents
                .iter(app.world())
                .next()
                .expect("the kernel made an agent")
        };
        View {
            app,
            agent,
            model,
            report,
            _runtime: runtime,
        }
    }

    fn press(&mut self, code: KeyCode) {
        let key = KeyInput::Event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
        self.app
            .world_mut()
            .resource_mut::<PendingInput>()
            .0
            .push(key);
        self.app.update();
    }

    /// Types `prompt` into the input, a key for each character, and sends it with Enter.
    fn send(&mut self, prompt: &str) {
        for character in prompt.chars() {
            self.press(KeyCode::Char(character));
        }
        self.press(KeyCode::Enter);
    }

    /// Runs the kernel until `turns` turns have ended.
    fn until_ended(&mut self, turns: usize) {
        let started = std::time::Instant::now();
        while self.app.world().resource::<Ended>().0.len() < turns {
            assert!(
                started.elapsed() < std::time::Duration::from_secs(20),
                "the turn ended: {}",
                self.screen()
            );
            self.app.update();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        self.app.update();
    }

    /// Types `prompt`, sends it and runs the kernel until one more turn has ended.
    fn turn(&mut self, prompt: &str) {
        let before = self.app.world().resource::<Ended>().0.len();
        self.send(prompt);
        self.until_ended(before + 1);
    }

    fn screen(&self) -> String {
        self.app
            .world()
            .resource::<TuiTestScreen>()
            .rows()
            .join("\n")
    }

    fn policy(&self) -> TurnPolicyBridge {
        self.app
            .world()
            .get::<TurnPolicy>(self.agent)
            .unwrap()
            .0
            .clone()
    }

    fn said(&self) -> String {
        serde_json::to_string(
            &self
                .app
                .world()
                .get::<Conversation>(self.agent)
                .unwrap()
                .messages()
                .to_vec(),
        )
        .unwrap()
    }
}

/// A model step that writes a file the project does not have yet.
fn write_todo(text: &str) -> Vec<MockStreamEvent> {
    call("w1", "write", json!({"path": "todo.txt", "content": text}))
}

fn todo(dir: &Path) -> Option<String> {
    fs::read_to_string(dir.join("todo.txt")).ok()
}

#[test]
fn a_prompt_typed_into_the_view_is_answered_on_its_screen() {
    let dir = plain_project();
    let mut view = View::new(&dir, None, None, vec![say("The codename is heron.")]);

    view.turn("hello there");

    let screen = view.screen();
    assert!(
        screen.contains("hello there"),
        "the prompt is in the transcript:\n{screen}"
    );
    assert!(
        screen.contains("The codename is heron."),
        "the answer is in the transcript:\n{screen}"
    );
    assert_eq!(view.model.request_count(), 1);
}

#[test]
fn the_status_line_says_the_mode_the_backend_and_the_directory_of_the_turn() {
    let dir = plain_project();
    let mut view = View::new(
        &dir,
        None,
        None,
        vec![say("Hello."), write_todo("two\n"), say("Fixed.")],
    );
    let place = dir.file_name().unwrap().to_str().unwrap().to_string();

    view.turn("hello there");
    let expected = policy_text(PermissionMode::ReadOnly, "general", &dir);
    assert_eq!(expected, format!("read_only · general · {place}"));
    assert!(view.screen().contains(&expected), "{}", view.screen());

    view.turn("fix the note");
    let expected = format!("workspace_write · general · {place}");
    assert!(view.screen().contains(&expected), "{}", view.screen());
    let items = format!(
        "{:?}",
        view.app.world().get::<StatusItems>(view.agent).unwrap()
    );
    assert!(items.contains(POLICY_ITEM), "{items}");
}

#[test]
fn each_prompt_is_given_the_policy_its_own_words_ask_for() {
    let dir = plain_project();
    let script = vec![
        say("Hello."),
        write_todo("two\n"),
        say("Fixed."),
        write_todo("three\n"),
        say("It says two."),
    ];
    let mut view = View::new(&dir, None, None, script);

    view.turn("hello there");
    assert_eq!(view.policy().permission_mode, PermissionMode::ReadOnly);

    view.turn("fix the note");
    assert_eq!(
        view.policy().permission_mode,
        PermissionMode::WorkspaceWrite
    );
    assert_eq!(todo(&dir).as_deref(), Some("two\n"), "{}", view.said());

    view.turn("what does the note say");
    assert_eq!(view.policy().permission_mode, PermissionMode::ReadOnly);
    assert_eq!(
        todo(&dir).as_deref(),
        Some("two\n"),
        "a turn that may not write left the file: {}",
        view.said()
    );
    assert!(view.said().contains("BLOCKED ["), "{}", view.said());
    assert_eq!((view.report.prompts(), view.report.refusals()), (3, 1));
}

#[test]
fn a_message_sent_while_a_turn_runs_leaves_the_turns_policy_as_it_is() {
    let dir = plain_project();
    let script = vec![
        call("s1", "shell", json!({"command": "sleep 1"})),
        write_todo("two\n"),
        say("Fixed."),
    ];
    let mut view = View::new(&dir, None, None, script);

    view.send("fix the note");
    let started = std::time::Instant::now();
    while !view.said().contains("sleep 1") {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "the command was called: {}",
            view.said()
        );
        view.app.update();
    }
    view.send("what does the note say");
    view.until_ended(1);

    assert_eq!(
        view.policy().permission_mode,
        PermissionMode::WorkspaceWrite
    );
    assert_eq!(todo(&dir).as_deref(), Some("two\n"), "{}", view.said());
}

#[test]
fn a_prompt_after_a_move_is_classified_in_the_directory_the_agent_works_in() {
    let dir = plain_project();
    let engine = cxx_project(ENGINE);
    let script = vec![
        call(
            "c1",
            "change_directory",
            json!({"path": engine.display().to_string()}),
        ),
        say("Moved."),
        say("Fixed."),
    ];
    let mut view = View::new(&dir, None, None, script);

    view.turn("where is the engine project");
    assert_eq!(view.policy().profile.active_backend, "general");

    view.turn("fix the engine");
    assert_eq!(
        view.policy().profile.active_backend,
        "cxx",
        "{}",
        view.said()
    );
    assert!(view.policy().cxx_backend_enabled);
}

#[test]
fn a_flow_that_leaves_writing_open_decides_from_the_policy_of_the_prompt() {
    let dir = cxx_project(ENGINE);
    let flow = project_flow(&dir, false);
    let script = vec![write_todo("two\n"), say("done")];
    let mut view = View::new(&dir, Some(flow), None, script);

    view.turn("fix the note");

    assert_eq!(
        view.policy().permission_mode,
        PermissionMode::WorkspaceWrite
    );
    assert_eq!(todo(&dir).as_deref(), Some("two\n"), "{}", view.said());
}

#[test]
fn the_view_writes_the_trace_of_each_prompt_and_each_model_step() {
    let dir = plain_project();
    let trace = dir.join("trace.jsonl");
    let mut view = View::new(
        &dir,
        None,
        Some(trace.clone()),
        vec![say("Hello."), write_todo("two\n"), say("Fixed.")],
    );

    view.turn("hello there");
    view.turn("fix the note");

    let events: Vec<Value> = fs::read_to_string(&trace)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let shape: Vec<(String, String)> = events
        .iter()
        .map(|event| {
            (
                event["source"].as_str().unwrap().to_string(),
                event["message"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let expected = [
        ("user", "hello there"),
        ("agent", "Hello."),
        ("user", "fix the note"),
        ("agent", ""),
        ("agent", "Fixed."),
    ];
    assert_eq!(
        shape,
        expected.map(|(source, message)| (source.to_string(), message.to_string()))
    );
    assert_eq!(events[3]["tool_calls"][0]["name"], "write_file");
    assert_eq!(
        events[2]["extra"]["turn_policy"]["permission_mode"],
        "workspace_write"
    );
    assert_eq!(
        (
            view.report.prompts(),
            view.report.first_prompt(),
            view.report.refusals()
        ),
        (2, "hello there".to_string(), 0)
    );
}

#[test]
fn what_the_flow_reports_for_the_person_is_shown_when_the_turn_ends() {
    let dir = cxx_project(ENGINE);
    let flow = handing_flow(&dir);
    let script = vec![
        call("t1", "run_tree", json!({"tree_id": "helper", "state": {}})),
        say("done"),
    ];
    let mut view = View::new(&dir, Some(flow), None, script);

    view.turn("fix the note");
    for _ in 0..5 {
        view.app.update();
    }

    assert!(
        view.said()
            .contains("Run tree helper (the run_tree tool, tree_id"),
        "{}",
        view.said()
    );
    assert!(
        view.screen().contains("[codebox] helper ran"),
        "{}",
        view.screen()
    );
}
