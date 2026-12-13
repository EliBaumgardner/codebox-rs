//! A run of the harness on Rig's kernel with nobody at it: one prompt in, the answer and the evaluation
//! suite's trace out. `add_harness` composes the harness on a kernel app (the models, the guardrails, the
//! harness's tools beside Rig's file, search and shell tools, the project's flow, the repository's instructions and
//! the system prompt of the turn's policy), and is what the kernel tests build too. `run_on_kernel` runs that app with Rig's own loop for a run
//! nobody sits at. The recorder reads the agent's conversation as it grows and writes one trace event for the
//! prompt and one for each model step with its tool calls, their results and the tokens the step used, in the
//! format the hand-written loop writes. An ending a check sent back is recorded on the step it held.
//! `run_session_turn` runs one prompt of a session that goes on across prompts: the agent starts from the
//! conversation so far, the run gives back the conversation it ends with, and a flag the session raises stops it.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, Result};
use rig_basics::print::{AppHeadlessExt, HeadlessEnded};
use rig_core::completion::message::{AssistantContent, Message, ToolResultContent, UserContent};
use rig_core::completion::Usage;
use rig_ecs::prelude::*;
use rig_ecs::session_log::SessionStore;
use rig_harness::clock::ClockPlugin;
use rig_harness::host::exit::ExitPlugin;
use rig_harness::per_call::{AppPerCallExt, PerCallShell};
use rig_harness::run::RunPlugin;
use rig_harness::services::{Processes, ProjectRoot, TokioRuntime, WorkDir};
use rig_harness::{HeadlessPlugins, PluginGroup};
use rig_memory::MemoryStore;
use rig_tools::{Edit, Read, Search, Shell, Write};
use serde_json::json;
use tokio::runtime::Handle;

use codebox_guardrails::TouchedLinesMap;
use codebox_runtime::flow::FlowHarness;

use crate::prompt::{build_system_prompt, WORKSPACE_PROMPT};
use crate::config::HarnessConfig;
use crate::kernel_directives::DirectivesPlugin;
use crate::kernel_flow::{FlowPlugin, FlowReports, HeldReplies, REPORT_MARK};
use crate::kernel_guardrails::{GuardrailsPlugin, TurnChanges, TurnPolicy};
use crate::kernel_hold::STOP_NOTE;
use crate::kernel_models::{configured_models_for_session, ModelsPlugin, SessionLinks};
use crate::kernel_response::{LastResponse, ResponseCheck, ResponsePlugin};
use crate::kernel_session::SessionPlugin;
use crate::kernel_tools::HarnessToolsPlugin;
use crate::{HarnessRunner, HeadlessRunOutput, RunTraceEvent, RunTraceWriter, TraceObservation, TraceToolCall, TraceUsage, TurnPolicyBridge};

/// The engine a kernel run names itself in its output and its trace.
pub const KERNEL_ENGINE: &str = "rust-rig-kernel";

/// The system prompt for work in a project on the kernel: the loop's, naming the tools the kernel has.
pub const KERNEL_WORKSPACE_PROMPT: &str = "You are codebox-rig, a disciplined software engineering agent. \
     Inspect before acting using the mounted workspace tools (`list`, `search`, `read`, `change_directory`). \
     When writes are permitted, always use `edit` or `write` (never `shell` sed/redirects) so CodeBox guardrails apply. \
     Keep tool calls minimal and accurate. The `session_state` section gives the directory the tools work in, the permission mode and the backend.";

const SOURCE_FIRST_PROMPT: &str = "You are codebox-rig, a disciplined software engineering agent. \
     Read named files directly. Otherwise narrow by directory or symbol before reading. Avoid repeated exploration. \
     When writes are permitted, always use `edit` or `write` (never `shell` sed/redirects) so CodeBox guardrails apply. \
     For implementation requests, make the requested changes and verify them or report the blocker. The `session_state` section gives the directory the tools work in, the permission mode and the backend.";

/// What every system prompt ends with, whatever the turn's mode: work to the criteria the user's message
/// states, test before saying something is feasible, and report a criterion that is not met instead of
/// building something else. Fixed text, so a provider's prefix cache is not broken by it.
pub const CRITERIA_PROCEDURE: &str = "Criteria: the user's messages set the criteria for your answer: what to check, a format, a unit or measure, and the cases or providers they name. \
     Work to exactly those criteria; a later message that changes one replaces the earlier one. \
     When the user asks whether something is feasible or possible, run a tool call that tests each case they name before you answer, give one verdict per case, and state first every case that is not feasible or that you could not test. \
     When a criterion cannot be met, say which one and why, and ask the user what to do. \
     Do not build something else in its place, do not describe a different result as the one they asked for, and do not report the work as done while a criterion is unmet.";

/// The start of a message a plugin sent the agent, as Rig labels one.
pub(crate) const PLUGIN_MESSAGE: &str = "[Output of ";

/// What the harness is made of for one app.
pub struct KernelRun {
    pub config: HarnessConfig,
    /// The policy of a turn the project's flow does not decide.
    pub policy: TurnPolicyBridge,
    pub flow: Option<FlowHarness>,
    /// The response tree every answered turn's reply is held to. With none, only an empty reply goes back.
    pub response: Option<ResponseCheck>,
    pub models: Models,
    /// The `vendor/model` the agent uses.
    pub choice: String,
}

impl KernelRun {
    /// The run the harness's settings describe for `prompt`: the provider's model, the policy the turn
    /// classifier gives the prompt and the flow the project names, as the hand-written loop's headless run
    /// takes them.
    pub async fn configured(config: HarnessConfig, session_id: &str, prompt: &str, tokio: Handle) -> Result<Self> {
        let policy = HarnessRunner::new().classify_turn(prompt, &config).await;
        Self::with_policy(config, session_id, policy, SessionLinks::default(), tokio).await
    }

    /// The run for a turn whose policy is already classified: the provider's model, reached through what the
    /// session keeps for it (`links`), and the flow the project names.
    pub async fn with_policy(config: HarnessConfig, session_id: &str, policy: TurnPolicyBridge, links: SessionLinks, tokio: Handle) -> Result<Self> {
        let (models, choice) = configured_models_for_session(&config, session_id, links, tokio).await?;
        Self::with_models(config, session_id, policy, models, choice)
    }

    /// The run for a turn whose policy and model are already chosen, with the flow the project names.
    pub fn with_models(config: HarnessConfig, session_id: &str, policy: TurnPolicyBridge, models: Models, choice: String) -> Result<Self> {
        let flow = FlowHarness::discover(&config.project_dir, session_id).map_err(|failure| anyhow!("the project's flow could not start: {failure}"))?;
        let response = ResponseCheck::bundled(&config.project_dir)?;
        Ok(Self { config, policy, flow, response, models, choice })
    }
}

/// Adds Rig's kernel and the harness to `app`. `tokio` runs what needs a runtime: a model's driver, a
/// subprocess, the flow's questions.
pub fn add_harness(app: &mut App, run: KernelRun, tokio: Handle) {
    let KernelRun { config, policy, flow, response, models, choice } = run;
    let prompted = config.clone();
    app.add_plugins((AgentPlugin, SessionLogPlugin))
        .insert_resource(SessionStore::new(MemoryStore::default()))
        .insert_resource(TokioRuntime(tokio.clone()))
        .insert_resource(ProjectRoot(config.project_dir.clone()))
        .add_plugins(ModelsPlugin::new(models, choice))
        .add_plugins(GuardrailsPlugin::new(config.clone(), policy))
        .add_plugins(ResponsePlugin::new(response))
        .add_plugins(SessionPlugin::new(config.clone()))
        .add_plugins(DirectivesPlugin)
        .add_plugins(HarnessToolsPlugin::new(config, tokio))
        .add_tool_per_call(Read::default(), ToolOptions::default());
    let workspace_prompt = if prompted.turn_profile_override.source_first {
        app.add_plugins(crate::kernel_navigation::NavigationPlugin);
        SOURCE_FIRST_PROMPT
    } else {
        app.add_tool_per_call(rig_tools::List::default(), ToolOptions::default());
        KERNEL_WORKSPACE_PROMPT
    };
    app.add_tool_per_call(Search::default(), ToolOptions::default())
        .add_tool_per_call(Edit::default(), ToolOptions::default())
        .add_tool_per_call(Write::default(), ToolOptions::default())
        .add_observer(move |decided: On<Insert<TurnPolicy>>, agents: Query<(&TurnPolicy, &Conversation)>, mut commands: Commands| {
            let Ok((TurnPolicy(policy), conversation)) = agents.get(decided.entity) else { return };
            let worked = conversation.messages().iter().any(|message| matches!(message.as_ref(), Message::Assistant(reply) if reply.content.iter().any(|block| matches!(block, AssistantContent::ToolCall(_)))));
            let looped = build_system_prompt(&prompted, policy, worked);
            let prompt = if looped == WORKSPACE_PROMPT { workspace_prompt.to_string() } else { looped };
            commands.entity(decided.entity).try_insert(SystemPrompt(format!("{prompt}\n\n{CRITERIA_PROCEDURE}")));
        });
    if let Some(flow) = flow {
        app.add_plugins(FlowPlugin::new(flow));
    }
    let processes = app.world_mut().get_resource_or_init::<Processes>().clone();
    processes.set(processes.launcher().without_env(HELD_KEYS));
    let shell = PerCallShell::new(Shell::default(), app.world_mut());
    app.add_tool_per_call(shell, ToolOptions::default());
}

/// The keys the harness holds, which no command an agent runs inherits.
pub const HELD_KEYS: [&str; 8] =
    ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY", "CODEBOX_API_KEY", "AWS_SECRET_ACCESS_KEY", "AWS_SESSION_TOKEN", "GITHUB_TOKEN", "GH_TOKEN"];

/// Runs `prompt` to its answer on a kernel app and returns what the hand-written loop's headless run returns.
/// With `trace_out`, writes the trace there as the run goes.
pub fn run_on_kernel(run: KernelRun, session_id: &str, prompt: &str, trace_out: Option<PathBuf>, tokio: Handle) -> Result<HeadlessRunOutput> {
    let turn = SessionTurn { earlier: Vec::new(), stop: Arc::new(AtomicBool::new(false)) };
    run_session_turn(run, session_id, prompt, trace_out, tokio, turn).map(|ended| ended.output)
}

/// What a session turn ends with.
pub struct TurnEnd {
    /// What the headless run returns.
    pub output: HeadlessRunOutput,
    /// The agent's conversation, the prompt and its answer included.
    pub conversation: Vec<Message>,
    /// The lines the turn added or changed, by file.
    pub touched_lines: TouchedLinesMap,
}

/// What a prompt of a session that goes on across prompts starts from.
pub struct SessionTurn {
    /// The conversation so far, which the agent starts from.
    pub earlier: Vec<Message>,
    /// Raised to stop the run: its turn ends where it is and the run returns.
    pub stop: Arc<AtomicBool>,
}

/// The conversation the agent starts from, until the agent is made.
#[derive(Resource)]
struct Earlier(Option<Vec<Message>>);

/// The flag that stops the run.
#[derive(Resource)]
struct Stop(Arc<AtomicBool>);

/// The exit code of a run its session stopped, as for an interrupt.
const STOPPED: u8 = 130;

/// Runs `prompt` as the next prompt of a session: the agent starts from `turn.earlier`, the trace is appended to
/// `trace_out`, and the run returns what the headless run returns with the conversation it ended with and the
/// lines it changed. A run whose `turn.stop` was raised ends at once with an error.
pub fn run_session_turn(run: KernelRun, session_id: &str, prompt: &str, trace_out: Option<PathBuf>, tokio: Handle, turn: SessionTurn) -> Result<TurnEnd> {
    let SessionTurn { earlier, stop } = turn;
    let report = Arc::new(Mutex::new(RunReport::default()));
    let writer = trace_out.map(RunTraceWriter::new).transpose()?;
    let start_commit = if writer.is_some() && std::env::var_os("CODEBOX_RECORD_START").is_some() {
        crate::session_store::clean_head(&run.config.project_dir)
    } else {
        None
    };
    let recorder = Recorder { start_commit, writer, session_id: session_id.to_string(), config: run.config.clone(), seen: earlier.len(), written: earlier.len(), usage: HashMap::new(), report: report.clone() };
    let (project_dir, base, choice) = (run.config.project_dir.clone(), run.policy.clone(), run.choice.clone());

    let mut app = App::new();
    // The binary sets up its own log before a run, so Bevy's is left out.
    app.add_plugins(HeadlessPlugins.build().disable::<bevy_log::LogPlugin>()).add_plugins((ExitPlugin, ClockPlugin, RunPlugin));
    add_harness(&mut app, run, tokio);
    let ended = report.clone();
    let moved = report.clone();
    let settled = report.clone();
    app.insert_resource(recorder)
        .add_observer(move |placed: On<Insert<WorkDir>>, dirs: Query<&WorkDir, With<Agent>>| {
            if let Ok(WorkDir(dir)) = dirs.get(placed.entity) {
                moved.lock().expect("the run's report").work_dir = Some(dir.clone());
            }
        })
        .add_observer(move |done: On<Add<Settled>>, turns: Query<&TurnOutcome>| {
            if let Ok(outcome) = turns.get(done.entity) {
                settled.lock().expect("the run's report").last_failed = matches!(outcome, TurnOutcome::Failed(_));
            }
        })
        .insert_resource(Earlier(Some(earlier.clone())))
        .insert_resource(Stop(stop.clone()))
        .add_observer(start_from_earlier)
        .add_systems(AgentPass, note_usage)
        .add_systems(Update, (stop_when_asked, record.after(AgentLoop)))
        .add_observer(move |end: On<HeadlessEnded>| {
            let mut report = ended.lock().expect("the run's report");
            (report.answer, report.why) = (end.answer.clone(), end.why.clone());
        })
        .run_headless(Some(prompt.to_string()));
    app.run();

    let report = std::mem::take(&mut *report.lock().expect("the run's report"));
    if stop.load(Ordering::SeqCst) {
        return Err(anyhow!("the turn was stopped"));
    }
    let conversation = if report.conversation.is_empty() { earlier } else { report.conversation.iter().map(|message| message.as_ref().clone()).collect() };
    // A turn whose stop checks still failed after its last hold has them added to its answer after the note.
    let stop_findings: Vec<String> = report.answer.as_deref().and_then(|answer| answer.split_once(STOP_NOTE)).map(|(_, findings)| findings.trim()).filter(|findings| !findings.is_empty()).map(|findings| vec![findings.to_string()]).unwrap_or_default();
    let (mut response, response_outcome) = answer_with_held(&report);
    // What the project's flow reported for the person running the turn follows the answer.
    if !report.flow_reports.is_empty() {
        response.push_str(&format!("\n\n{REPORT_MARK}{}", report.flow_reports.join("\n")));
    }
    // A model that reports no tokens has them estimated: the turn's from the prompt and the answer, the
    // context from the whole conversation the next prompt starts from, so compaction and the status line
    // see its real size. On 2026-12-07 the context was estimated from the prompt and the answer alone and
    // read ~1.1k while the agy command line was sent ~135k tokens.
    let estimated = report.prompt_tokens == 0 && report.completion_tokens == 0;
    let (prompt_tokens, completion_tokens, context_tokens) = if estimated {
        let (asked, answered) = ((prompt.len() as u64).div_ceil(4), (response.len() as u64).div_ceil(4));
        (asked, answered, conversation_chars(&conversation).div_ceil(4).max(asked + answered))
    } else {
        (report.prompt_tokens, report.completion_tokens, report.context_tokens)
    };
    let output = HeadlessRunOutput {
        session_id: session_id.to_string(),
        engine: KERNEL_ENGINE.to_string(),
        execution_mode: format!("kernel_{choice}"),
        policy: report.policy.unwrap_or(base),
        response,
        project_dir: report.work_dir.unwrap_or(project_dir),
        turns_executed: report.steps,
        guardrail_interventions: report.refusals,
        touched_files: report.touched.into_iter().collect(),
        prompt_tokens,
        completion_tokens,
        cache_read_tokens: report.cache_read_tokens,
        cache_creation_tokens: report.cache_creation_tokens,
        context_tokens,
        tokens_estimated: estimated,
        stop_findings,
        response_outcome,
    };
    Ok(TurnEnd { output, conversation, touched_lines: report.touched_lines })
}

/// Writes the suite's trace of `app`'s agent to `trace_out` as it works, for an app that lives across prompts.
pub(crate) fn add_trace(app: &mut App, trace_out: Option<PathBuf>, session_id: &str, config: HarnessConfig) -> Result<TraceReport> {
    let writer = trace_out.map(RunTraceWriter::new).transpose()?;
    let report = Arc::new(Mutex::new(RunReport::default()));
    let recorder = Recorder { start_commit: None, writer, session_id: session_id.to_string(), config, seen: 0, written: 0, usage: HashMap::new(), report: report.clone() };
    app.insert_resource(recorder).add_systems(AgentPass, note_usage).add_systems(Update, record.after(AgentLoop));
    Ok(TraceReport(report))
}

/// Gives the agent the conversation so far as it is made, before the prompt reaches it.
fn start_from_earlier(made: On<Add<Conversation>>, mut earlier: ResMut<Earlier>, mut agents: Query<&mut Conversation, With<Agent>>) {
    let Ok(mut conversation) = agents.get_mut(made.entity) else { return };
    if let Some(messages) = earlier.0.take() {
        conversation.0.extend(messages);
    }
}

/// The characters of a conversation's text, tool calls and tool results.
fn conversation_chars(messages: &[Message]) -> u64 {
    let mut chars = 0usize;
    for message in messages {
        match message {
            Message::System { content } => chars += content.len(),
            Message::User { content } => {
                for part in content {
                    match part {
                        UserContent::Text(text) => chars += text.text.len(),
                        UserContent::ToolResult(result) => {
                            for block in &result.content {
                                if let ToolResultContent::Text(text) = block {
                                    chars += text.text.len();
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Message::Assistant(reply) => {
                for block in &reply.content {
                    match block {
                        AssistantContent::Text(text) => chars += text.text.len(),
                        AssistantContent::ToolCall(call) => chars += serde_json::Value::Object(call.function.arguments.clone()).to_string().len(),
                        _ => {}
                    }
                }
            }
        }
    }
    chars as u64
}

/// Ends the run once its session raised the stop flag.
fn stop_when_asked(stop: Res<Stop>, mut exit: MessageWriter<AppExit>) {
    if stop.0.load(Ordering::SeqCst) {
        exit.write(AppExit::from_code(STOPPED));
    }
}

/// The outcome of a run the model ended without answering.
const NEEDS_YOU: &str = "needsYou";

/// The run's answer and the outcome it states. A reply the project's flow held stays part of the answer, as the
/// flow's directives assume, and what the model said after it follows. A last turn that failed after a hold has
/// the rig's account of the failure added; with no reply at all, the rig writes the answer from what the run did.
fn answer_with_held(report: &RunReport) -> (String, Option<String>) {
    let said = report.answer.as_deref().and_then(|answer| answer.split(STOP_NOTE).next()).map(str::trim).unwrap_or_default();
    let held = report.held_replies.join("\n\n");
    match (&report.answer, held.is_empty()) {
        (Some(answer), true) if !said.is_empty() => (answer.clone(), report.outcome.clone()),
        (Some(answer), false) if !said.is_empty() => (format!("{held}\n\n{answer}"), report.outcome.clone()),
        (_, false) if report.last_failed => (format!("{held}\n\n{}", unanswered_response(report)), Some(NEEDS_YOU.to_string())),
        (_, false) => (held, report.outcome.clone()),
        _ => (unanswered_response(report), Some(NEEDS_YOU.to_string())),
    }
}

/// The response the rig writes when the model ended a run without one, from what the run did.
fn unanswered_response(report: &RunReport) -> String {
    let why = report.why.clone().unwrap_or_else(|| "the model gave no text".to_string());
    let changed = if report.touched.is_empty() { "none".to_string() } else { report.touched.iter().cloned().collect::<Vec<_>>().join(", ") };
    format!(
        "[codebox] The model ended this run without answering, so the rig wrote this from what the run did.\n- Outcome: needs you. The request was not answered: {why}\n- Files changed: {changed}\n- Model steps: {}; calls refused: {}",
        report.steps, report.refusals
    )
}

/// What a run adds up as its trace is written.
#[derive(Default)]
struct RunReport {
    answer: Option<String>,
    why: Option<String>,
    policy: Option<TurnPolicyBridge>,
    touched: BTreeSet<String>,
    steps: usize,
    refusals: usize,
    /// The outcome the response check found the last reply states.
    outcome: Option<String>,
    prompt_tokens: u64,
    completion_tokens: u64,
    cache_read_tokens: u64,
    cache_creation_tokens: u64,
    context_tokens: u64,
    /// The agent's conversation as the run last saw it.
    conversation: Vec<Arc<Message>>,
    /// The lines the run's turns added or changed, by file.
    touched_lines: TouchedLinesMap,
    /// The directory the agent last worked in, which `change_directory` moves.
    work_dir: Option<PathBuf>,
    /// What the project's flow reported for the person running the turn.
    flow_reports: Vec<String>,
    /// The replies the project's flow held and sent back, which stay part of the answer.
    held_replies: Vec<String>,
    /// Whether the run's last turn failed, such as a flow that stopped it, rather than ending in silence.
    last_failed: bool,
    /// How many prompts the user sent.
    prompts: usize,
    /// The first of them.
    first_prompt: String,
}

/// What a session's trace added up, for the session's archive entry.
#[derive(Clone)]
pub struct TraceReport(Arc<Mutex<RunReport>>);

impl TraceReport {
    /// How many prompts the user sent.
    pub fn prompts(&self) -> usize {
        self.0.lock().expect("the run's report").prompts
    }

    /// The first prompt the user sent.
    pub fn first_prompt(&self) -> String {
        self.0.lock().expect("the run's report").first_prompt.clone()
    }

    /// How many calls a guardrail or the flow refused.
    pub fn refusals(&self) -> usize {
        self.0.lock().expect("the run's report").refusals
    }
}

#[derive(Resource)]
struct Recorder {
    start_commit: Option<String>,
    writer: Option<RunTraceWriter>,
    session_id: String,
    config: HarnessConfig,
    /// How many messages the conversation had before the run: their tokens are not the run's.
    seen: usize,
    /// How many it has written events for.
    written: usize,
    /// The tokens of the model step whose reply is the message at each index.
    usage: HashMap<usize, Usage>,
    report: Arc<Mutex<RunReport>>,
}

/// The texts and the tool results of a user message.
fn user_parts(content: &[UserContent]) -> (Vec<String>, Vec<TraceObservation>) {
    let mut texts = Vec::new();
    let mut results = Vec::new();
    for part in content {
        match part {
            UserContent::Text(text) => texts.push(text.text.clone()),
            UserContent::ToolResult(result) => {
                let said: Vec<String> = result.content.iter().map(|item| match item {
                    ToolResultContent::Text(text) => text.text.clone(),
                    ToolResultContent::Json { value, .. } => value.to_string(),
                    _ => "[content that is not text]".to_string(),
                }).collect();
                results.push(TraceObservation { call_id: result.call.to_string(), content: said.join("\n"), full_content: None });
            }
            _ => {}
        }
    }
    (texts, results)
}

/// The name the trace files a kernel tool under: the trace names a tool by what it does, in the hand-written
/// loop's words, whichever harness ran it, and the evaluation suite reads those names.
fn traced_name(tool: &str) -> &str {
    match tool {
        "read" => "read_file",
        "list" => "list_dir",
        "search" => "search_files",
        "edit" => "edit_file",
        "write" => "write_file",
        "shell" => "run_shell",
        other => other,
    }
}

/// A plugin's refusal of a call, as the guardrails and the flow word one.
fn refused(observation: &TraceObservation) -> bool {
    observation.content.contains("BLOCKED [") || observation.content.contains("[FLOW_DENIED]")
}

impl Recorder {
    fn event(&self, source: &str, message: String) -> RunTraceEvent {
        RunTraceEvent { session_id: self.session_id.clone(), source: source.to_string(), message, tool_calls: Vec::new(), observations: Vec::new(), usage: None, extra: Some(json!({"engine": KERNEL_ENGINE})) }
    }

    fn append(&self, event: &RunTraceEvent) {
        if let Some(writer) = &self.writer
            && let Err(error) = writer.append(event)
        {
            tracing::warn!("the trace could not be written: {error:#}");
        }
    }

    /// Writes the user's prompt with the policy of its turn. What a plugin sent the agent is no event of its
    /// own: it is on the step it sent back.
    fn write_prompt(&mut self, texts: Vec<String>, policy: &TurnPolicyBridge) {
        let texts: Vec<String> = texts.into_iter().filter(|text| !text.starts_with(PLUGIN_MESSAGE)).collect();
        if texts.is_empty() {
            return;
        }
        let provider = &self.config.provider;
        let mut event = self.event("user", texts.join("\n"));
        event.extra = Some(json!({"start_commit": self.start_commit, "turn_policy": policy, "project_dir": self.config.project_dir.display().to_string(), "provider": provider.provider, "model": provider.model, "engine": KERNEL_ENGINE}));
        self.append(&event);
        let mut report = self.report.lock().expect("the run's report");
        report.prompts += 1;
        if report.first_prompt.is_empty() {
            report.first_prompt = event.message;
        }
    }

    /// Writes the model step whose reply is at `written` and whose tool results are in `after`. `next` is the
    /// message that follows them: when a plugin sent it, the step's ending was sent back with it.
    fn write_step(&mut self, reply: &[AssistantContent], after: &[Arc<Message>], next: Option<&Message>) {
        let mut event = self.event("agent", String::new());
        let mut texts = Vec::new();
        for block in reply {
            match block {
                AssistantContent::Text(text) => texts.push(text.text.clone()),
                AssistantContent::ToolCall(call) => event.tool_calls.push(TraceToolCall { id: call.id.to_string(), name: traced_name(call.function.name.as_str()).to_string(), arguments: serde_json::Value::Object(call.function.arguments.clone()) }),
                _ => {}
            }
        }
        event.message = texts.join("\n");
        for message in after {
            if let Message::User { content } = message.as_ref() {
                event.observations.extend(user_parts(content).1);
            }
        }
        if let Some(Message::User { content }) = next {
            let sent: Vec<String> = user_parts(content).0.into_iter().filter(|text| text.starts_with(PLUGIN_MESSAGE)).collect();
            if !sent.is_empty() {
                event.extra = Some(json!({"engine": KERNEL_ENGINE, "stop_gate": {"findings": sent, "held": true}}));
            }
        }
        let used = self.usage.remove(&self.written).unwrap_or_default();
        event.usage = Some(TraceUsage { prompt_tokens: used.input_tokens.unwrap_or(0), completion_tokens: used.output_tokens.unwrap_or(0), cost_usd: 0.0 });
        self.append(&event);

        let mut report = self.report.lock().expect("the run's report");
        report.steps += 1;
        report.refusals += event.observations.iter().filter(|observation| refused(observation)).count();
        report.prompt_tokens += used.input_tokens.unwrap_or(0);
        report.completion_tokens += used.output_tokens.unwrap_or(0);
        report.cache_read_tokens += used.cached_input_tokens.unwrap_or(0);
        report.cache_creation_tokens += used.cache_creation_input_tokens.unwrap_or(0);
        report.context_tokens = used.input_tokens.unwrap_or(0) + used.output_tokens.unwrap_or(0);
    }
}

/// Whether the message carries a tool's result, which belongs to the step before it.
fn is_result(message: &Message) -> bool {
    matches!(message, Message::User { content } if content.iter().any(|part| matches!(part, UserContent::ToolResult(_))))
}

/// What the recorder reads of the agent.
type Recorded<'w, 's> = Query<
    'w,
    's,
    (&'static Conversation, &'static TurnPolicy, Option<&'static ActiveTurn>, Option<&'static LastResponse>, Option<&'static FlowReports>, Option<&'static HeldReplies>),
    With<Agent>,
>;

/// The agents whose last reply's tokens changed.
type Replied<'w, 's> = Query<'w, 's, (&'static Conversation, &'static LastUsage), (With<Agent>, Changed<LastUsage>)>;

/// In each pass of the agent loop: files the tokens of the agent's last reply under the reply's place in the
/// conversation. `LastUsage` holds only the last reply's, and an agent has one model call at a time, so a
/// reply's tokens are read in the pass after it arrives, before another can replace them.
fn note_usage(mut recorder: ResMut<Recorder>, agents: Replied) {
    for (conversation, LastUsage(anchor)) in &agents {
        if let Some(anchor) = anchor
            && let Some(index) = conversation.0.index_of(anchor.through)
            && index >= recorder.seen
        {
            recorder.usage.entry(index).or_insert(anchor.usage);
        }
    }
}

/// After the agent loop: notes the tokens of each new reply, then writes every message and every model step
/// that is whole. A step is whole once something follows its tool results or its turn has ended.
fn record(mut recorder: ResMut<Recorder>, agents: Recorded, turns: Query<&TurnChanges>) {
    let Some((conversation, TurnPolicy(policy), active, response, flow_reports, held)) = agents.iter().next() else { return };
    let messages = conversation.messages();
    {
        let mut report = recorder.report.lock().expect("the run's report");
        report.conversation = messages.to_vec();
        report.policy = Some(policy.clone());
        report.outcome = response.and_then(|response| response.outcome.clone());
        report.flow_reports = flow_reports.map(|reports| reports.0.clone()).unwrap_or_default();
        report.held_replies = held.map(|held| held.0.clone()).unwrap_or_default();
        if let Some(changes) = active.and_then(|active| turns.get(active.turn()).ok()) {
            for (path, lines) in changes.touched_lines() {
                report.touched.insert(path.display().to_string());
                let kept = report.touched_lines.entry(path).or_default();
                kept.extend(lines);
                kept.sort_unstable();
                kept.dedup();
            }
        }
    }
    while let Some(message) = messages.get(recorder.written) {
        match message.as_ref() {
            Message::Assistant(reply) => {
                let first = recorder.written + 1;
                let end = first + messages[first..].iter().take_while(|next| is_result(next)).count();
                if end == messages.len() && active.is_some() {
                    return;
                }
                recorder.write_step(&reply.content, &messages[first..end], messages.get(end).map(Arc::as_ref));
                recorder.written = end;
            }
            Message::User { content } => {
                recorder.write_prompt(user_parts(content).0, policy);
                recorder.written += 1;
            }
            Message::System { .. } => recorder.written += 1,
        }
    }
}

/// A test's host: one prompt on the kernel with `driver` as its model, in the project and under the policy given.
#[cfg(test)]
pub(crate) async fn run_with_driver(
    driver: Arc<dyn crate::model_driver::ModelTurnDriver>,
    session_id: &str,
    prompt: &str,
    config: HarnessConfig,
    policy: TurnPolicyBridge,
) -> Result<HeadlessRunOutput> {
    let tokio = Handle::current();
    let mut connector = rig_core::catalog::Connector::default();
    let choice = crate::kernel_models::provide_driver(&mut connector, "test-driver", "one", driver, tokio.clone())?;
    let run = KernelRun { config, policy, flow: None, response: None, models: Models(connector), choice };
    let (session_id, prompt) = (session_id.to_string(), prompt.to_string());
    tokio::task::spawn_blocking(move || run_on_kernel(run, &session_id, &prompt, None, tokio)).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_the_flow_held_stays_in_the_answer_and_what_followed_is_added() {
        let held = vec!["Yes: a velocity 0 note plays at 63.".to_string()];
        let mut report = RunReport { held_replies: held.clone(), why: Some("the model ended the turn without a message".to_string()), ..RunReport::default() };
        assert_eq!(answer_with_held(&report).0, held[0], "the model may end with nothing after a hold that asks only for corrections");
        report.answer = Some("Correction: the editor cannot set a velocity below 1.".to_string());
        assert_eq!(answer_with_held(&report).0, format!("{}\n\nCorrection: the editor cannot set a velocity below 1.", held[0]));
        report.answer = None;
        report.last_failed = true;
        let (stopped, outcome) = answer_with_held(&report);
        assert!(stopped.starts_with(&held[0]) && stopped.contains("needs you"), "a failure after the hold is reported after the reply: {stopped}");
        assert_eq!(outcome.as_deref(), Some(NEEDS_YOU));
        report.held_replies.clear();
        report.answer = Some("Correction: the editor cannot set a velocity below 1.".to_string());
        assert_eq!(answer_with_held(&report).0, "Correction: the editor cannot set a velocity below 1.");
    }

    #[test]
    fn a_run_without_an_answer_is_reported_from_what_it_did() {
        let mut report = RunReport { why: Some("the model ended the turn without a message".to_string()), steps: 3, refusals: 1, ..RunReport::default() };
        report.touched.insert("src/calc.py".to_string());
        let response = unanswered_response(&report);
        assert!(response.contains("needs you") && response.contains("the model ended the turn without a message"), "{response}");
        assert!(response.contains("Files changed: src/calc.py") && response.contains("Model steps: 3; calls refused: 1"), "{response}");
    }
}
