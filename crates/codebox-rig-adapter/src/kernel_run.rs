//! A run of the harness on Rig's kernel with nobody at it: one prompt in, the answer and the evaluation
//! suite's trace out. `add_harness` composes the harness on a kernel app (the models, the guardrails, the
//! harness's tools beside Rig's file, search and shell tools, the project's flow, the repository's instructions and
//! the system prompt of the turn's policy), and is what the kernel tests build too. `run_on_kernel` runs that app with Rig's own loop for a run
//! nobody sits at. The recorder reads the agent's conversation as it grows and writes one trace event for the
//! prompt and one for each model step with its tool calls, their results and the tokens the step used, in the
//! format the hand-written loop writes. An ending a check sent back is recorded on the step it held. A model call
//! whose reply Rig leaves out of the conversation, such as one cut off at the output limit with nothing in it, is
//! one event too, with its tokens and why it was left out, and so is a model call a plugin made beside the
//! turn's own, such as the one that writes a header's boundary cases, so the trace's tokens are the provider's.
//! `run_session_turn` runs one prompt of a session that goes on across prompts: the agent starts from the
//! conversation so far, the run gives back the conversation it ends with, and a flag the session raises stops it.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow};
use rig_basics::print::{AppHeadlessExt, HeadlessEnded};
use rig_core::completion::message::{
    AssistantContent, Message, ToolResultContent, UserContent, turn_failure,
};
use rig_core::completion::{Effort, GenerationOptions, Reasoning, Usage};
use rig_core::effect::Answered;
use rig_core::tool::{ExitStatus, ToolOutput};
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

use crate::config::HarnessConfig;
use crate::kernel_correction::{Correction, Next};
use crate::kernel_directives::DirectivesPlugin;
use crate::kernel_flow::{FlowPlugin, FlowReports, HeldReplies, REPORT_MARK};
use crate::kernel_guardrails::{GuardrailsPlugin, TurnChanges, TurnPolicy};
use crate::kernel_hold::{Applied, STOP_NOTE};
use crate::kernel_models::{ModelsPlugin, SessionLinks, configured_models_for_session};
use crate::kernel_recovery::RecoveryPlugin;
use crate::kernel_response::{LastResponse, ResponseCheck, ResponsePlugin};
use crate::kernel_session::SessionPlugin;
use crate::kernel_tools::HarnessToolsPlugin;
use crate::kernel_verification::VerificationPlugin;
use crate::prompt::{WORKSPACE_PROMPT, build_system_prompt};
use crate::{
    HarnessRunner, HeadlessRunOutput, RunTraceEvent, RunTraceWriter, TraceObservation,
    TraceToolCall, TraceUsage, TurnPolicyBridge,
};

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
    /// The session the run belongs to. On an API route every agent's calls share one prompt-cache key derived
    /// from it, across the session's prompts; with none, Rig keys each agent's calls by the agent's id.
    pub session_id: Option<String>,
}

impl KernelRun {
    /// The run the harness's settings describe for `prompt`: the provider's model, the policy the turn
    /// classifier gives the prompt and the flow the project names, as the hand-written loop's headless run
    /// takes them.
    pub async fn configured(
        config: HarnessConfig,
        session_id: &str,
        prompt: &str,
        tokio: Handle,
    ) -> Result<Self> {
        let policy = HarnessRunner::new().classify_turn(prompt, &config).await;
        Self::with_policy(config, session_id, policy, SessionLinks::default(), tokio).await
    }

    /// The run for a turn whose policy is already classified: the provider's model, reached through what the
    /// session keeps for it (`links`), and the flow the project names.
    pub async fn with_policy(
        config: HarnessConfig,
        session_id: &str,
        policy: TurnPolicyBridge,
        links: SessionLinks,
        tokio: Handle,
    ) -> Result<Self> {
        let (models, choice) =
            configured_models_for_session(&config, session_id, links, tokio).await?;
        Self::with_models(config, session_id, policy, models, choice)
    }

    /// The run for a turn whose policy and model are already chosen, with the flow the project names.
    pub fn with_models(
        config: HarnessConfig,
        session_id: &str,
        policy: TurnPolicyBridge,
        models: Models,
        choice: String,
    ) -> Result<Self> {
        let flow = FlowHarness::discover(&config.project_dir, session_id)
            .map_err(|failure| anyhow!("the project's flow could not start: {failure}"))?;
        let response = ResponseCheck::bundled(&config.project_dir)?;
        Ok(Self {
            config,
            policy,
            flow,
            response,
            models,
            choice,
            session_id: Some(session_id.to_string()),
        })
    }
}

/// Adds Rig's kernel and the harness to `app`. `tokio` runs what needs a runtime: a model's driver, a
/// subprocess, the flow's questions.
pub fn add_harness(app: &mut App, run: KernelRun, tokio: Handle) {
    let KernelRun {
        config,
        policy,
        flow,
        response,
        models,
        choice,
        session_id,
    } = run;
    if !config.provider.is_cli_driver() && !config.provider.is_bridge() {
        crate::kernel_cache::SessionCache::for_model(&models, &choice, session_id.as_deref())
            .add_to(app);
    }
    if config.provider.provider == "openai" && config.provider.model == "coder" {
        app.insert_resource(crate::kernel_recovery::LocalContinuation {
            retain_reads: config.turn_profile_override.retain_restart_reads,
        });
    }
    if config.turn_profile_override.deduplicate_reads {
        app.insert_resource(crate::read_references::ReadReferences {
            savings: crate::ReadSavings::default(),
        })
        .add_systems(
            AgentPass,
            reference_reads
                .in_set(PrepareSystems::Fit)
                .after(fit_requests),
        );
    }
    // Keep the same schedule with and without a rule. Registering another system only
    // for the child can reorder unrelated checks in the model's input.
    app.insert_resource(crate::kernel_situation::SituationRules(
        config.turn_profile_override.situation_rules.clone(),
    ))
    .add_systems(
        AgentPass,
        crate::kernel_situation::apply_rules
            .in_set(PrepareSystems::Fit)
            .before(fit_requests),
    );
    let prompted = config.clone();
    app.add_plugins((AgentPlugin, SessionLogPlugin))
        .insert_resource(SessionStore::new(MemoryStore::default()))
        .insert_resource(TokioRuntime(tokio.clone()))
        .insert_resource(ProjectRoot(config.project_dir.clone()))
        .add_plugins(ModelsPlugin::new(models, choice))
        .add_plugins(GuardrailsPlugin::new(config.clone(), policy))
        .add_plugins(ResponsePlugin::new(response))
        .add_plugins(RecoveryPlugin)
        .add_plugins(VerificationPlugin)
        .init_resource::<SideCalls>()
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

const BOUND_OUTPUT: &str = r#"
"$@" 2>&1 | {
    head -c "$0" || exit 125
    if [ "$(head -c 1 | wc -c)" -ne 0 ]; then
        printf '\n[stopped: shell output exceeded %s bytes]\n' "$0"
        exit 125
    fi
}
"#;

type SettlingTools<'w, 's> = Query<
    'w,
    's,
    (
        &'static ToolRequest,
        &'static Published,
        &'static mut Outcome,
    ),
    (ReadyToSettle, ToolCalls),
>;

fn shell_allowance(seconds: u64, finish_by: Option<u64>, now: u64) -> u64 {
    // A zero timeout can mean unlimited to a tool. The worker timer still
    // bounds a late call, even when only one second remains.
    finish_by.map_or(seconds, |end| seconds.min(end.saturating_sub(now).max(1)))
}

fn bound_worker_shell(app: &mut App, seconds: u64, finish_by: Option<u64>) {
    let processes = app.world().resource::<Processes>();
    let launcher = processes.launcher();

    let bytes = rig_tools::OutputLimit::default().bytes.to_string();
    let mut prefix: Vec<std::ffi::OsString> =
        ["bash", "-o", "pipefail", "-c", BOUND_OUTPUT, &bytes]
            .into_iter()
            .map(Into::into)
            .collect();

    prefix.extend(launcher.prefix.iter().cloned());

    processes.set(launcher.wrapped(prefix));

    let deadline = move |mut calls: Query<&mut ToolRequest, Added<Admitted>>| {
        for mut request in &mut calls {
            if request.call.function.name.as_str() != "shell" {
                continue;
            }
            let args = &mut request.call.function.arguments;
            let allowance = shell_allowance(seconds, finish_by, crate::eval_clock::now_secs());
            let timeout = args.entry("timeout_secs").or_insert(json!(allowance));
            if timeout.is_null()
                || timeout
                    .as_u64()
                    .is_some_and(|value| value > allowance || (finish_by.is_some() && value == 0))
            {
                *timeout = json!(allowance);
            }
        }
    };
    let explain_timeout = move |mut calls: SettlingTools| {
        for (request, published, mut outcome) in &mut calls {
            if request.call.function.name.as_str() != "shell"
                || !matches!(
                    published.0.get::<ExitStatus>(),
                    Ok(Some(ExitStatus::TimedOut))
                )
            {
                continue;
            }
            let (text, _) = crate::kernel_hold::said(&outcome);
            let (printed, status) = rig_tools::split_status(&text);
            if status.is_none() || !printed.is_empty() {
                continue;
            }
            let elapsed = request.call.function.arguments["timeout_secs"]
                .as_u64()
                .unwrap_or(seconds);
            let note = format!(
                "[timed out after {elapsed}s and stopped without output. The worker allows at most {seconds}s per command. Check for a loop or run a smaller check.]"
            );
            if text != note {
                *outcome = outcome
                    .tool_result()
                    .with_output(ToolOutput::text(note))
                    .into();
            }
        }
    };

    app.add_systems(
        AgentPass,
        (
            deadline.in_set(PrepareSystems::Edit),
            explain_timeout.in_set(ReviewSystems::Edit),
        ),
    );
}

/// The keys the harness holds, which no command an agent runs inherits.
pub const HELD_KEYS: [&str; 8] = [
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "GEMINI_API_KEY",
    "CODEBOX_API_KEY",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "GITHUB_TOKEN",
    "GH_TOKEN",
];

/// Runs `prompt` to its answer on a kernel app and returns what the hand-written loop's headless run returns.
/// With `trace_out`, writes the trace there as the run goes.
pub fn run_on_kernel(
    run: KernelRun,
    session_id: &str,
    prompt: &str,
    trace_out: Option<PathBuf>,
    tokio: Handle,
) -> Result<HeadlessRunOutput> {
    let turn = SessionTurn {
        earlier: Vec::new(),
        spent: 0,
        stop: Arc::new(AtomicBool::new(false)),
    };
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
    pub spent: u64,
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
pub fn run_session_turn(
    run: KernelRun,
    session_id: &str,
    prompt: &str,
    trace_out: Option<PathBuf>,
    tokio: Handle,
    turn: SessionTurn,
) -> Result<TurnEnd> {
    let SessionTurn {
        earlier,
        spent,
        stop,
    } = turn;
    let report = Arc::new(Mutex::new(RunReport::default()));
    let writer = trace_out.map(RunTraceWriter::new).transpose()?;
    let start_commit = if writer.is_some() && std::env::var_os("CODEBOX_RECORD_START").is_some() {
        crate::session_store::clean_head(&run.config.project_dir)
    } else {
        None
    };
    let limits = RequestLimits::configured(&run.config, spent);
    let recorder = Recorder {
        start_commit,
        writer,
        session_id: session_id.to_string(),
        config: run.config.clone(),
        seen: earlier.len(),
        written: earlier.len(),
        usage: HashMap::new(),
        unanswered: Vec::new(),
        report: report.clone(),
    };
    let (project_dir, base, choice) = (
        run.config.project_dir.clone(),
        run.policy.clone(),
        run.choice.clone(),
    );

    let mut app = App::new();
    // The binary sets up its own log before a run, so Bevy's is left out.
    app.add_plugins(HeadlessPlugins.build().disable::<bevy_log::LogPlugin>())
        .add_plugins((ExitPlugin, ClockPlugin, RunPlugin));
    let required = run.config.turn_profile_override.require_edit
        && run.config.provider.provider == "openai"
        && run.config.provider.model == "coder"
        && run.config.provider.base_url.is_some();
    let profile = run.config.turn_profile_override.clone();
    let isolated = run.flow.is_none() && run.config.provider.base_url.is_some();
    let direct = run.config.provider.provider == "openai"
        && run.config.provider.model == "coder"
        && run.config.provider.base_url.is_some()
        && run
            .config
            .turn_profile_override
            .edit_reserve_tokens
            .is_some()
        && std::env::var_os("CODEBOX_EVAL_SHELL_SECONDS").is_none()
        && std::env::var_os("CODEBOX_EVAL_FINISH_BY").is_none();
    add_harness(&mut app, run, tokio);
    if let Ok(value) = std::env::var("CODEBOX_EVAL_SHELL_SECONDS") {
        let seconds = value.parse::<u64>()?;
        anyhow::ensure!(seconds > 0, "CODEBOX_EVAL_SHELL_SECONDS must be positive");
        let finish_by = std::env::var("CODEBOX_EVAL_SHELL_FINISH_BY")
            .ok()
            .map(|v| v.parse::<u64>())
            .transpose()?;
        bound_worker_shell(&mut app, seconds, finish_by);
        if let Ok(raw) = std::env::var("CODEBOX_EVAL_CORRECTION_FILES") {
            anyhow::ensure!(
                isolated,
                "correction requires a local worker without project flow"
            );
            let initial = limits
                .as_ref()
                .and_then(|l| l.finish_by)
                .ok_or_else(|| anyhow!("missing local worker deadline"))?;
            let end = finish_by.ok_or_else(|| anyhow!("missing submission deadline"))?;
            app.insert_resource(Correction::new(&project_dir, &raw, seconds, end, initial)?)
                .add_systems(
                    AgentPass,
                    crate::kernel_correction::guard.in_set(Stage::Gate),
                );
            if !required {
                app.add_systems(AgentPass, retry_truncated_text.in_set(ReviewSystems::Act));
            }
        }
    }
    let delivery = if required {
        let reserve = profile
            .edit_reserve_tokens
            .ok_or_else(|| anyhow!("require_edit needs edit_reserve_tokens"))?;
        anyhow::ensure!(
            profile.max_turns > 0,
            "require_edit needs a positive step budget"
        );
        Some(crate::kernel_required::install(
            &mut app,
            profile.max_turns,
            reserve,
        ))
    } else {
        None
    };
    if direct && !required {
        app.add_systems(AgentPass, retry_truncated_text.in_set(ReviewSystems::Act))
            .add_systems(
                AgentPass,
                direct_retry.in_set(PrepareSystems::Fit).after(fit_requests),
            )
            .add_systems(
                AgentPass,
                crate::kernel_correction::guard_direct.in_set(Stage::Gate),
            );
    }
    let ended = report.clone();
    let moved = report.clone();
    let settled = report.clone();
    if let Some(limits) = limits {
        app.insert_resource(limits)
            .add_systems(AgentPass, fit_requests.in_set(PrepareSystems::Fit));
    }
    app.insert_resource(recorder)
        .add_observer(
            move |placed: On<Insert<WorkDir>>, dirs: Query<&WorkDir, With<Agent>>| {
                if let Ok(WorkDir(dir)) = dirs.get(placed.entity) {
                    moved.lock().expect("the run's report").work_dir = Some(dir.clone());
                }
            },
        )
        .add_observer(move |done: On<Add<Settled>>, turns: Query<&TurnOutcome>| {
            if let Ok(outcome) = turns.get(done.entity) {
                settled.lock().expect("the run's report").last_failed =
                    matches!(outcome, TurnOutcome::Failed(_));
            }
        })
        .insert_resource(Earlier(Some(earlier.clone())))
        .insert_resource(Stop(stop.clone()))
        .add_observer(start_from_earlier)
        .add_systems(
            AgentPass,
            (
                note_usage.in_set(PrepareSystems::Compose),
                charge_unanswered.in_set(ReviewSystems::Edit),
            ),
        )
        .add_systems(Update, record_side_calls.after(AgentLoop).before(record))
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
    let conversation = if report.conversation.is_empty() {
        earlier
    } else {
        report
            .conversation
            .iter()
            .map(|message| message.as_ref().clone())
            .collect()
    };
    // A turn whose stop checks still failed after its last hold has them added to its answer after the note.
    let mut stop_findings: Vec<String> = report
        .answer
        .as_deref()
        .and_then(|answer| answer.split_once(STOP_NOTE))
        .map(|(_, findings)| findings.trim())
        .filter(|findings| !findings.is_empty())
        .map(|findings| vec![findings.to_string()])
        .unwrap_or_default();
    let (mut response, mut response_outcome) = answer_with_held(&report);
    if delivery.as_ref().is_some_and(|proof| proof.missing()) {
        let reason =
            "No authorized C++ source change was verified on disk. The repair is unfinished.";
        stop_findings.push(reason.to_owned());
        response = format!("[codebox] {reason}");
        response_outcome = Some(NEEDS_YOU.to_owned());
    }
    if report.missing_edit {
        let reason = "The reply reached the output limit and no source change landed.";
        stop_findings.push(reason.to_owned());
        response = format!("[codebox] {reason}");
        response_outcome = Some(NEEDS_YOU.to_owned());
    }
    if let Some(failure) = &report.check_failure {
        stop_findings.push(failure.clone());
        response = format!("[codebox] Public check unresolved. {failure}");
        response_outcome = Some(NEEDS_YOU.to_owned());
    }
    // What the project's flow reported for the person running the turn follows the answer.
    if !report.flow_reports.is_empty() {
        response.push_str(&format!(
            "\n\n{REPORT_MARK}{}",
            report.flow_reports.join("\n")
        ));
    }
    // A model that reports no tokens has them estimated: the turn's from the prompt and the answer, the
    // context from the whole conversation the next prompt starts from, so compaction and the status line
    // see its real size. On 2026-12-07 the context was estimated from the prompt and the answer alone and
    // read ~1.1k while the agy command line was sent ~135k tokens.
    let estimated = report.prompt_tokens == 0 && report.completion_tokens == 0;
    let (prompt_tokens, completion_tokens, context_tokens) = if estimated {
        let (asked, answered) = (
            (prompt.len() as u64).div_ceil(4),
            (response.len() as u64).div_ceil(4),
        );
        (
            asked,
            answered,
            conversation_chars(&conversation)
                .div_ceil(4)
                .max(asked + answered),
        )
    } else {
        (
            report.prompt_tokens,
            report.completion_tokens,
            report.context_tokens,
        )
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
        read_savings: report.read_savings,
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
    Ok(TurnEnd {
        output,
        conversation,
        touched_lines: report.touched_lines,
    })
}

/// Writes the suite's trace of `app`'s agent to `trace_out` as it works, for an app that lives across prompts.
pub(crate) fn add_trace(
    app: &mut App,
    trace_out: Option<PathBuf>,
    session_id: &str,
    config: HarnessConfig,
) -> Result<TraceReport> {
    let writer = trace_out.map(RunTraceWriter::new).transpose()?;
    let report = Arc::new(Mutex::new(RunReport::default()));
    let recorder = Recorder {
        start_commit: None,
        writer,
        session_id: session_id.to_string(),
        config,
        seen: 0,
        written: 0,
        usage: HashMap::new(),
        unanswered: Vec::new(),
        report: report.clone(),
    };
    app.insert_resource(recorder)
        .add_systems(
            AgentPass,
            (note_usage, charge_unanswered.in_set(ReviewSystems::Edit)),
        )
        .add_systems(
            Update,
            (
                record_side_calls.after(AgentLoop).before(record),
                record.after(AgentLoop),
            ),
        );
    Ok(TraceReport(report))
}

/// Gives the agent the conversation so far as it is made, before the prompt reaches it.
fn start_from_earlier(
    made: On<Add<Conversation>>,
    mut earlier: ResMut<Earlier>,
    mut agents: Query<&mut Conversation, With<Agent>>,
) {
    let Ok(mut conversation) = agents.get_mut(made.entity) else {
        return;
    };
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
                        AssistantContent::ToolCall(call) => {
                            chars += serde_json::Value::Object(call.function.arguments.clone())
                                .to_string()
                                .len()
                        }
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

/// The run's answer and the outcome it states. The model's last reply is the answer: the project's flow and the
/// response check send a reply back for a new one, and their directives, and those of the trees the model runs
/// on the way (`answer_check` reaching `send` says to send the checked draft as the reply), tell the model that
/// the reply it sends next is what the user reads. A reply the flow held is the answer only when the model ended
/// with nothing after it, as the hold allows when nothing needs correcting. Shown together, a held reply and the
/// one after it read as the same answer twice (live, 2026-12-17). A last turn that failed after a hold has the
/// rig's account of the failure added; with no reply at all, the rig writes the answer from what the run did.
fn answer_with_held(report: &RunReport) -> (String, Option<String>) {
    let said = report
        .answer
        .as_deref()
        .and_then(|answer| answer.split(STOP_NOTE).next())
        .map(str::trim)
        .unwrap_or_default();
    let held = report.held_replies.last().cloned().unwrap_or_default();
    match (&report.answer, held.is_empty()) {
        (Some(answer), _) if !said.is_empty() => (answer.clone(), report.outcome.clone()),
        (_, false) if report.last_failed => (
            format!("{held}\n\n{}", unanswered_response(report)),
            Some(NEEDS_YOU.to_string()),
        ),
        (_, false) => (held, report.outcome.clone()),
        _ => (unanswered_response(report), Some(NEEDS_YOU.to_string())),
    }
}

/// The response the rig writes when the model ended a run without one, from what the run did.
fn unanswered_response(report: &RunReport) -> String {
    let why = report
        .why
        .clone()
        .unwrap_or_else(|| "the model gave no text".to_string());
    let changed = if report.touched.is_empty() {
        "none".to_string()
    } else {
        report
            .touched
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "[codebox] The model ended this run without answering, so the rig wrote this from what the run did.\n- Outcome: needs you. The request was not answered: {why}\n- Files changed: {changed}\n- Model steps: {}; calls refused: {}",
        report.steps, report.refusals
    )
}

/// What a run adds up as its trace is written.
#[derive(Default)]
struct RunReport {
    check_failure: Option<String>,
    missing_edit: bool,
    checks: HashMap<usize, String>,
    answer: Option<String>,
    why: Option<String>,
    policy: Option<TurnPolicyBridge>,
    touched: BTreeSet<String>,
    steps: usize,
    refusals: usize,
    read_savings: crate::ReadSavings,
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
        self.0
            .lock()
            .expect("the run's report")
            .first_prompt
            .clone()
    }

    /// How many calls a guardrail or the flow refused.
    pub fn refusals(&self) -> usize {
        self.0.lock().expect("the run's report").refusals
    }
}

#[derive(Resource)]
pub(crate) struct Recorder {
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
    /// The model calls whose replies Rig left out of the conversation, which have no event yet.
    unanswered: Vec<Unanswered>,
    report: Arc<Mutex<RunReport>>,
}

/// A model call whose reply is not in the conversation: one Rig left out, or one a plugin made beside the
/// turn's own.
struct Unanswered {
    /// The place in the conversation its reply would have had, or that the conversation had reached.
    at: usize,
    /// Why Rig left the reply out, in rig-core's words; for a plugin's call, what the call was for.
    why: String,
    usage: Usage,
    /// For a plugin's call: what the model replied.
    side: Option<String>,
}

/// A model call a plugin made beside the turn's own, whose reply never enters the conversation.
pub(crate) struct SideCall {
    /// What the call was for, as the trace names it.
    pub(crate) purpose: &'static str,
    pub(crate) usage: Usage,
    /// What the model replied.
    pub(crate) reply: String,
}

/// The plugins' own model calls that have settled and have no trace event yet. The plugin that made a call
/// takes its tokens off the episode's budget itself (`RequestLimits::spend`); the recorder adds them to the
/// run's totals and writes the event.
#[derive(Resource, Default)]
pub(crate) struct SideCalls(pub(crate) Vec<SideCall>);

/// The texts and the tool results of a user message.
fn user_parts(content: &[UserContent]) -> (Vec<String>, Vec<TraceObservation>) {
    let mut texts = Vec::new();
    let mut results = Vec::new();
    for part in content {
        match part {
            UserContent::Text(text) => texts.push(text.text.clone()),
            UserContent::ToolResult(result) => {
                let said: Vec<String> = result
                    .content
                    .iter()
                    .map(|item| match item {
                        ToolResultContent::Text(text) => text.text.clone(),
                        ToolResultContent::Json { value, .. } => value.to_string(),
                        _ => "[content that is not text]".to_string(),
                    })
                    .collect();
                results.push(TraceObservation {
                    call_id: result.call.to_string(),
                    content: said.join("\n"),
                    full_content: None,
                });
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
        RunTraceEvent {
            session_id: self.session_id.clone(),
            source: source.to_string(),
            message,
            tool_calls: Vec::new(),
            observations: Vec::new(),
            usage: None,
            extra: Some(json!({"engine": KERNEL_ENGINE})),
        }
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
        for note in texts
            .iter()
            .filter(|text| crate::kernel_recovery::is_checkpoint(text))
        {
            let mut event = self.event("system", note.clone());
            event.extra = Some(json!({"engine": KERNEL_ENGINE, "context_restart": true}));
            self.append(&event);
        }
        for note in texts
            .iter()
            .filter(|text| text.starts_with(PLUGIN_MESSAGE) && text.contains("[FIRST_EDIT]"))
        {
            let mut event = self.event("system", note.clone());
            event.extra = Some(json!({"engine": KERNEL_ENGINE, "first_edit_retry": true}));
            self.append(&event);
        }
        let texts: Vec<String> = texts
            .into_iter()
            .filter(|text| !text.starts_with(PLUGIN_MESSAGE))
            .collect();
        if texts.is_empty() {
            return;
        }
        let provider = &self.config.provider;
        let mut event = self.event("user", texts.join("\n"));
        event.extra = Some(
            json!({"start_commit": self.start_commit, "turn_policy": policy, "project_dir": self.config.project_dir.display().to_string(), "provider": provider.provider, "model": provider.model, "engine": KERNEL_ENGINE}),
        );
        self.append(&event);
        let mut report = self.report.lock().expect("the run's report");
        report.prompts += 1;
        if report.first_prompt.is_empty() {
            report.first_prompt = event.message;
        }
    }

    /// Writes the model step whose reply is at `written` and whose tool results are in `after`. `next` is the
    /// message that follows them: when a plugin sent it, the step's ending was sent back with it.
    fn write_step(
        &mut self,
        reply: &[AssistantContent],
        after: &[Arc<Message>],
        next: Option<&Message>,
    ) {
        let mut event = self.event("agent", String::new());
        let mut texts = Vec::new();
        for block in reply {
            match block {
                AssistantContent::Text(text) => texts.push(text.text.clone()),
                AssistantContent::ToolCall(call) => event.tool_calls.push(TraceToolCall {
                    id: call.id.to_string(),
                    name: traced_name(call.function.name.as_str()).to_string(),
                    arguments: serde_json::Value::Object(call.function.arguments.clone()),
                }),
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
            let sent: Vec<String> = user_parts(content)
                .0
                .into_iter()
                .filter(|text| {
                    text.starts_with(PLUGIN_MESSAGE)
                        && !crate::kernel_recovery::is_checkpoint(text)
                        && !text.contains("[FIRST_EDIT]")
                })
                .collect();
            if !sent.is_empty() {
                event.extra = Some(
                    json!({"engine": KERNEL_ENGINE, "stop_gate": {"findings": sent, "held": true}}),
                );
            }
        }
        // Report tool failures by call id, including batched reads. Never infer a
        // successful read or accepted edit from the assistant's request alone.
        let errors: Vec<_> = after
            .iter()
            .flat_map(|m| m.results())
            .filter(|r| r.is_error)
            .map(|r| r.call.to_string())
            .collect();
        if !errors.is_empty() {
            event
                .extra
                .get_or_insert_with(|| json!({"engine": KERNEL_ENGINE}))["tool_errors"] =
                json!(errors);
        }
        let used = self.usage.remove(&self.written).unwrap_or_default();
        event.usage = Some(TraceUsage {
            prompt_tokens: used.input_tokens.unwrap_or(0),
            completion_tokens: used.output_tokens.unwrap_or(0),
            cost_usd: 0.0,
        });
        self.append(&event);

        let mut report = self.report.lock().expect("the run's report");
        report.steps += 1;
        report.refusals += event
            .observations
            .iter()
            .filter(|observation| refused(observation))
            .count();
        report.prompt_tokens += used.input_tokens.unwrap_or(0);
        report.completion_tokens += used.output_tokens.unwrap_or(0);
        report.cache_read_tokens += used.cached_input_tokens.unwrap_or(0);
        report.cache_creation_tokens += used.cache_creation_input_tokens.unwrap_or(0);
        report.context_tokens = used.input_tokens.unwrap_or(0) + used.output_tokens.unwrap_or(0);
    }

    /// Writes one event for each model call whose reply was left out of the conversation before the message
    /// the trace is at, or when the trace has written all `len` messages there are: an agent step with no
    /// message, its tokens and why it has no message. A plugin's own call is such a step with what the model
    /// replied as its message and what the call was for as `side_call`. The run's totals took its tokens when
    /// it was charged.
    fn write_unanswered(&mut self, len: usize) {
        let written = self.written;
        let (due, later): (Vec<Unanswered>, Vec<Unanswered>) = std::mem::take(&mut self.unanswered)
            .into_iter()
            .partition(|call| call.at <= written || written >= len);
        self.unanswered = later;
        for call in due {
            let mut event = self.event("agent", String::new());
            event.usage = Some(TraceUsage {
                prompt_tokens: call.usage.input_tokens.unwrap_or(0),
                completion_tokens: call.usage.output_tokens.unwrap_or(0),
                cost_usd: 0.0,
            });
            event.extra = Some(match &call.side {
                Some(_) => json!({"engine": KERNEL_ENGINE, "side_call": call.why}),
                None => json!({"engine": KERNEL_ENGINE, "unanswered": call.why}),
            });
            event.message = call.side.unwrap_or_default();
            self.append(&event);
        }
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
    (
        &'static Conversation,
        &'static TurnPolicy,
        Option<&'static ActiveTurn>,
        Option<&'static LastResponse>,
        Option<&'static FlowReports>,
        Option<&'static HeldReplies>,
    ),
    With<Agent>,
>;

/// What a run on the local model may still spend: the context window of one request, the most tokens one
/// reply may hold, and the tokens the episode has left. `reasoning` is what a call asks for when nothing
/// else chose (`CODEBOX_REASONING_EFFORT`: `off`, or Rig's word for a level such as `low`, `medium` or
/// `xhigh`). Without it a call names no level and the model's template chooses, which for the PC's `coder`
/// is its highest: on 2026-12-14 every live attempt that failed had a reply cut off at the output limit
/// before its first edit (`ongoing-issues/cpp-evaluator-at-floor.md`).
#[derive(Resource, Clone)]
pub(crate) struct RequestLimits {
    window: u64,
    output: u64,
    reserve: u64,
    remaining: u64,
    finish_by: Option<u64>,
    reasoning: Option<Reasoning>,
    edit_reserve: Option<std::num::NonZeroU32>,
}

/// The reasoning `word` asks for: none for `off`, else the level Rig names by that word; `None` for a word
/// Rig has no level for.
fn reasoning_named(word: &str) -> Option<Reasoning> {
    let word = word.trim();
    if word == "off" {
        return Some(Reasoning::Off);
    }
    let level: Option<Effort> =
        serde_json::from_value(serde_json::Value::String(word.to_string())).ok();
    level.map(Reasoning::Effort)
}

/// Sends a call with `reasoning` when the call has no reasoning choice of its own.
fn reason_at(options: &mut GenerationOptions, reasoning: Option<&Reasoning>) {
    if options.reasoning.is_none() {
        options.reasoning = reasoning.cloned();
    }
}

impl RequestLimits {
    fn configured(config: &HarnessConfig, spent: u64) -> Option<Self> {
        if config.provider.provider != "openai" || config.provider.model != "coder" {
            return None;
        }
        let read = |name| {
            std::env::var(name)
                .ok()?
                .parse::<u64>()
                .ok()
                .filter(|n| *n > 0)
        };
        let window = read("CODEBOX_CONTEXT_WINDOW")?;
        let (output, reserve, remaining) = match read("CODEBOX_REPLY_RESERVE") {
            Some(reserve) if reserve < window => (window, reserve, u64::MAX),
            Some(_) => return None,
            None => {
                let output = read("CODEBOX_MAX_OUTPUT_TOKENS")?;
                let remaining = read("CODEBOX_EPISODE_TOKENS")
                    .unwrap_or(u64::MAX)
                    .saturating_sub(spent);

                (output, output, remaining)
            }
        };
        let reasoning = std::env::var("CODEBOX_REASONING_EFFORT")
            .ok()
            .and_then(|word| reasoning_named(&word));

        let finish_by = if reserve < output {
            read("CODEBOX_EVAL_FINISH_BY")
        } else {
            None
        };

        // A full-window request without a deadline has no known output ceiling
        // until the controller counts the prompt. Do not guess it here.
        let edit_reserve = config
            .turn_profile_override
            .edit_reserve_tokens
            .filter(|_| {
                config.provider.base_url.is_some() && (finish_by.is_some() || reserve == output)
            });
        Some(Self {
            window,
            output,
            reserve,
            remaining,
            finish_by,
            reasoning,
            edit_reserve,
        })
    }

    /// The desktop generated about 52 tokens/sec on long calls. Leave a margin
    /// for prompt processing. The independent worker timer remains authoritative.
    fn timed_output(&self, now: u64) -> u64 {
        let Some(deadline) = self.finish_by else {
            return self.output;
        };

        self.output
            .min(deadline.saturating_sub(now).saturating_mul(35))
    }

    fn available_output(&self) -> u64 {
        self.timed_output(crate::eval_clock::now_secs())
    }

    /// Whether the episode has room for a request that calls a tool and the request that follows its result.
    /// With less, the next request is the last: `fit` offers it no tools and asks for the final answer.
    pub(crate) fn affords_a_tool_call(&self) -> bool {
        self.remaining >= self.window.saturating_mul(2)
            && (self.finish_by.is_none() || self.available_output() >= 512)
    }

    /// The most tokens one reply may hold.
    pub(crate) fn reply_tokens(&self) -> u64 {
        self.available_output().max(1)
    }

    /// Takes the tokens of a model call that is not the turn's own off what the episode has left.
    pub(crate) fn spend(&mut self, usage: &Usage) {
        self.remaining = self
            .remaining
            .saturating_sub(usage.input_tokens.unwrap_or(0))
            .saturating_sub(usage.output_tokens.unwrap_or(0));
    }

    fn allocation(&self, requested: Option<u64>) -> (u64, u64) {
        let output = requested.unwrap_or(self.output).min(self.reply_tokens());
        let reserve = self.reserve.min(output);
        let capacity = self.window.min(self.remaining);

        (capacity.saturating_sub(reserve), output)
    }

    /// Only the full-window meter can re-fit a retained exchange as a unit.
    pub(crate) fn restart_read_bytes(&self) -> Option<u64> {
        (self.reserve < self.output).then(|| self.window.saturating_sub(self.reserve))
    }

    fn fit(&self, call: &mut ModelRequest, last_request: bool) {
        let (input, output) = self.allocation(call.request.max_tokens);

        if last_request && self.finish_by.is_some() {
            let final_limit = call
                .request
                .max_tokens
                .unwrap_or(512)
                .min(512)
                .min(self.window);
            call.request_mut().max_tokens = Some(final_limit);
            reason_at(&mut call.request_mut().options, self.reasoning.as_ref());
        } else {
            call.request_mut().max_tokens = Some(output);
            reason_at(&mut call.request_mut().options, self.reasoning.as_ref());
        }
        if last_request {
            call.request_mut().tools.clear();
            if let Some(prompt) = &mut call.prompt {
                let instruction = "The episode budget allows one final answer. Report the actual result and any unfinished work now. Do not call tools.";
                prompt
                    .sections
                    .push(rig_core::completion::Section::new("budget", instruction));
            }
        }

        let prompt = call.prompt.as_ref().map(|prompt| prompt.text());
        let tools = serde_json::to_string(&call.request.tools).ok();
        if let Some(history) = &mut call.history {
            let parts = (prompt.as_deref(), tools.as_deref());
            let budget = if self.reserve < self.output {
                crate::compaction::ToolTextBudget::PerResult(input)
            } else {
                crate::compaction::ToolTextBudget::Shared(input)
            };

            crate::compaction::fit_tool_text(history, parts, budget);
        }
    }
}

#[derive(Component)]
pub(crate) struct FinalAnswerOnly;

type AdmittedCalls<'w, 's> =
    Query<'w, 's, (&'static mut ModelRequest, &'static CallOf), (Added<Admitted>, With<TurnCall>)>;

// Inspect the fitted copy only. Rig's canonical entries and the recorder retain every byte.
fn reference_reads(
    mut calls: AdmittedCalls,
    mut stats: ResMut<crate::read_references::ReadReferences>,
    recorder: Option<Res<Recorder>>,
) {
    for (mut call, _) in &mut calls {
        let Some(history) = &mut call.history else {
            continue;
        };
        let saved = crate::read_references::replace_duplicates(history);
        if saved.references == 0 {
            continue;
        }
        stats.savings.add(saved);
        if let Some(recorder) = &recorder {
            recorder
                .report
                .lock()
                .expect("the run's report")
                .read_savings = stats.savings;
        }
    }
}

/// llama.cpp b12556 supports this field alongside effort. Rig 0.47.2
/// rejects typed Reasoning::Budget for this provider. Use its raw extension
/// on the outgoing request only, keeping the total and the tool set intact.
fn reserve_first_edit(call: &mut ModelRequest, reserve: std::num::NonZeroU32) {
    if matches!(
        call.request.options.reasoning,
        Some(Reasoning::Off | Reasoning::Budget { .. })
    ) || !call
        .request
        .tools
        .iter()
        .any(|t| matches!(t.name.as_str(), "edit" | "write"))
    {
        return;
    }
    let Some(history) = &call.history else { return };
    let messages = history.messages();
    let Some(start) = messages
        .iter()
        .rposition(|m| crate::kernel_response::is_request(m))
    else {
        return;
    };
    let read = messages[start + 1..].iter().any(|m| {
        matches!(m.as_ref(), Message::User { content } if content.iter().any(|part| {
            matches!(part, UserContent::ToolResult(r) if !r.is_error && r.name.as_str() == "read")
        }))
    });
    if !read {
        return;
    }
    apply_write_reserve(call, reserve);
}

pub(crate) fn apply_write_reserve(call: &mut ModelRequest, reserve: std::num::NonZeroU32) {
    let Some(output) = call.request.max_tokens else {
        return;
    };
    if matches!(
        call.request.options.reasoning,
        Some(Reasoning::Off | Reasoning::Budget { .. })
    ) {
        return;
    }
    let params = call
        .request_mut()
        .additional_params
        .get_or_insert_with(|| json!({}));
    if let Some(fields) = params.as_object_mut()
        && !fields.contains_key("thinking_budget_tokens")
    {
        fields
            .entry("reasoning_budget_tokens")
            .or_insert(json!(output.saturating_sub(u64::from(reserve.get()))));
    }
}

/// A reserved edit call still has the option of answering in prose. For the
/// explicit local repair contract only, one cut-off explanation can continue
/// on its original clock. A successful read and a previous edit offer are required.
#[derive(Component)]
struct OfferedEdit;

type InterruptedText<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static TurnOutcome,
        &'static TurnOf,
        Option<&'static TurnChanges>,
        &'static crate::kernel_recovery::TruncatedText,
    ),
    (
        With<crate::kernel_recovery::TruncatedText>,
        With<OfferedEdit>,
        Without<Settled>,
        Without<FinalAnswerOnly>,
    ),
>;

fn retry_truncated_text(
    turns: InterruptedText,
    mut agents: Query<(&TurnPolicy, &mut Conversation)>,
    mut state: Option<ResMut<Correction>>,
    limits: Option<Res<RequestLimits>>,
    recorder: Res<Recorder>,
    mut commands: Commands,
) {
    for (turn, outcome, &TurnOf(agent), changes, truncated) in &turns {
        if !matches!(outcome, TurnOutcome::Answered(_))
            || changes.is_some_and(|c| !c.touched_lines().is_empty())
        {
            continue;
        }
        let Ok((TurnPolicy(policy), mut history)) = agents.get_mut(agent) else {
            continue;
        };
        if !policy.allow_writes || !policy.cxx_backend_enabled {
            continue;
        }
        if let Some(state) = state.as_deref_mut() {
            if !state.needs_first_edit() {
                continue;
            }
            state.request_first_edit();
            recorder
                .report
                .lock()
                .expect("the run's report")
                .check_failure
                .clone_from(&state.failure);
        } else {
            let Some(retry) = crate::kernel_correction::LocalEdit::from_reads(
                &history.0,
                &recorder.config.project_dir,
                truncated.0,
            ) else {
                continue;
            };
            recorder
                .report
                .lock()
                .expect("the run's report")
                .missing_edit = true;
            commands.entity(turn).insert(retry);
        }
        commands
            .entity(turn)
            .remove::<crate::kernel_recovery::TruncatedText>()
            .remove::<OfferedEdit>();
        if limits.as_ref().is_some_and(|l| !l.affords_a_tool_call()) {
            continue;
        }
        let author = rig_core::conversation::Author::plugin("first-edit");
        let header = author.header().unwrap_or_default();
        let text = format!(
            "{header}[FIRST_EDIT] The previous reply was truncated without a write. Complete the authorized change now or identify the blocker."
        );
        history
            .0
            .push(rig_core::conversation::Entry::new(Message::user(text)).by(author));
        commands.spawn((HoldOf(turn), Name::new("one focused first edit")));
        commands.spawn((TurnCall, CallOf(turn), ForAgent(agent)));
    }
}

/// Direct CLI turns have no evaluator script or synthetic deadline. Limit
/// the single retry to the previous measured output and the configured cap.
fn direct_retry(
    mut calls: AdmittedCalls,
    mut turns: Query<(
        &TurnOf,
        Option<&TurnChanges>,
        Option<&mut crate::kernel_correction::LocalEdit>,
    )>,
    policies: Query<&TurnPolicy>,
    recorder: Res<Recorder>,
    mut commands: Commands,
) {
    let Some(reserve) = recorder.config.turn_profile_override.edit_reserve_tokens else {
        return;
    };
    for (mut call, &CallOf(turn)) in &mut calls {
        let Ok((&TurnOf(agent), changes, retry)) = turns.get_mut(turn) else {
            continue;
        };
        let Ok(TurnPolicy(policy)) = policies.get(agent) else {
            continue;
        };
        if !policy.allow_writes
            || !policy.cxx_backend_enabled
            || policy.profile.mode != codebox_runtime::TurnMode::Code
        {
            continue;
        }
        let changed = changes.is_some_and(|c| !c.touched_lines().is_empty());
        if let Some(mut retry) = retry {
            if retry.waiting {
                retry.focus(&mut call);
                apply_write_reserve(&mut call, reserve);
            } else if changed {
                retry.complete = true;
                recorder
                    .report
                    .lock()
                    .expect("the run's report")
                    .missing_edit = false;
            } else if !retry.complete {
                call.request_mut().tools.clear();
                commands.entity(turn).try_insert(FinalAnswerOnly);
            }
        } else if !changed
            && call
                .request
                .tools
                .iter()
                .any(|tool| tool.name.as_str() == "edit")
        {
            commands.entity(turn).try_insert(OfferedEdit);
        } else {
            commands.entity(turn).try_remove::<OfferedEdit>();
        }
    }
}

pub(crate) fn fit_requests(
    limits: Res<RequestLimits>,
    mut calls: AdmittedCalls,
    turns: Query<(&TurnOf, Option<&TurnChanges>)>,
    policies: Query<(&TurnPolicy, &Conversation)>,
    mut correction: Option<ResMut<Correction>>,
    (processes, recorder, proof): (
        Res<Processes>,
        Res<Recorder>,
        Option<Res<crate::kernel_required::Delivery>>,
    ),
    mut commands: Commands,
) {
    for (mut call, &CallOf(turn)) in &mut calls {
        if correction.is_some() {
            commands.entity(turn).try_remove::<OfferedEdit>();
        }
        let mut last_request = !limits.affords_a_tool_call();
        if let Some(state) = correction.as_deref_mut()
            && let Ok((&TurnOf(agent), changes)) = turns.get(turn)
            && let Ok((TurnPolicy(policy), history)) = policies.get(agent)
        {
            let tracked = proof.as_ref().map_or_else(
                || changes.is_some_and(|c| !c.touched_lines().is_empty()),
                |state| state.delivered(),
            );
            let next = state.prepare(
                &mut call,
                policy,
                &recorder.config,
                &processes,
                tracked,
                |message| {
                    recorder
                        .report
                        .lock()
                        .expect("the run's report")
                        .checks
                        .insert(history.messages().len(), message.to_owned());
                },
            );
            recorder
                .report
                .lock()
                .expect("the run's report")
                .check_failure
                .clone_from(&state.failure);
            match next {
                Next::Ordinary => {}
                Next::Report => last_request = true,
                Next::Focus => {
                    limits.fit(&mut call, last_request);
                    if last_request {
                        commands.entity(turn).try_insert(FinalAnswerOnly);
                    } else if let Some(reserve) = limits.edit_reserve {
                        apply_write_reserve(&mut call, reserve);
                    }
                    continue;
                }
                Next::Repair(deadline) => {
                    let extended = RequestLimits {
                        finish_by: Some(deadline),
                        ..limits.clone()
                    };
                    if extended.edit_reserve.is_none() {
                        call.request_mut().options.reasoning = Some(Reasoning::Off);
                    }
                    extended.fit(&mut call, false);
                    if let Some(reserve) = extended.edit_reserve {
                        apply_write_reserve(&mut call, reserve);
                    }
                    continue;
                }
            }
        }
        limits.fit(&mut call, last_request);
        if last_request {
            commands.entity(turn).try_insert(FinalAnswerOnly);
        } else if let Some(reserve) = limits.edit_reserve
            && let Ok((&TurnOf(agent), changes)) = turns.get(turn)
            && policies
                .get(agent)
                .is_ok_and(|(policy, _)| policy.0.allow_writes)
            && changes.is_none_or(|c| c.touched_lines().is_empty())
        {
            reserve_first_edit(&mut call, reserve);
            if correction.is_some()
                && call
                    .request
                    .additional_params
                    .as_ref()
                    .is_some_and(|p| p.get("reasoning_budget_tokens").is_some())
            {
                commands.entity(turn).try_insert(OfferedEdit);
            }
        }
    }
}

/// The agents whose last reply's tokens changed.
type Replied<'w, 's> =
    Query<'w, 's, (&'static Conversation, &'static LastUsage), (With<Agent>, Changed<LastUsage>)>;

/// In each pass of the agent loop: files the tokens of the agent's last reply under the reply's place in the
/// conversation. `LastUsage` holds only the last reply's, and an agent has one model call at a time, so a
/// reply's tokens are read in the pass after it arrives, before another can replace them.
fn note_usage(
    mut recorder: ResMut<Recorder>,
    agents: Replied,
    mut limits: Option<ResMut<RequestLimits>>,
) {
    for (conversation, LastUsage(anchor)) in &agents {
        if let Some(anchor) = anchor
            && let Some(index) = conversation.0.index_of(anchor.through)
            && index >= recorder.seen
            && let std::collections::hash_map::Entry::Vacant(slot) = recorder.usage.entry(index)
        {
            slot.insert(anchor.usage);
            if let Some(budget) = limits.as_deref_mut() {
                let input = anchor.usage.input_tokens.unwrap_or_default();
                let output = anchor.usage.output_tokens.unwrap_or_default();
                budget.remaining = budget
                    .remaining
                    .saturating_sub(input)
                    .saturating_sub(output);
            }
        }
    }
}

struct Charged;

/// The model calls of a turn that answered and are about to settle, each once.
type AnsweredCalls<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Outcome, &'static ForAgent),
    (With<TurnCall>, ReadyToSettle, Without<Applied<Charged>>),
>;

/// In Review: a model call whose reply Rig is about to leave out of the conversation (rig-core's turn-failure
/// rule: a reply the output limit cut off before any text or tool call, or one the provider failed) is charged
/// exactly once. Such a reply never becomes the agent's `LastUsage`, so `note_usage` never sees its tokens, and
/// the provider counted them. They go to the run's totals and off the episode's budget here, and the call gets
/// its own trace event when the trace reaches the place its reply would have had.
fn charge_unanswered(
    mut recorder: ResMut<Recorder>,
    calls: AnsweredCalls,
    agents: Query<&Conversation, With<Agent>>,
    mut limits: Option<ResMut<RequestLimits>>,
    mut commands: Commands,
) {
    for (call, outcome, &ForAgent(agent)) in &calls {
        commands.entity(call).insert(Applied::<Charged>::new());
        let Ok(Answered::Completion(response)) = &outcome.0 else {
            continue;
        };
        let Some(why) = turn_failure(
            &response.choice,
            Some(&response.stop()),
            response.finish_reason().as_ref(),
        ) else {
            continue;
        };
        let Ok(conversation) = agents.get(agent) else {
            continue;
        };
        let usage = response.usage;
        let (input, output) = (
            usage.input_tokens.unwrap_or(0),
            usage.output_tokens.unwrap_or(0),
        );
        if let Some(budget) = limits.as_deref_mut() {
            budget.remaining = budget
                .remaining
                .saturating_sub(input)
                .saturating_sub(output);
        }
        {
            let mut report = recorder.report.lock().expect("the run's report");
            report.steps += 1;
            report.prompt_tokens += input;
            report.completion_tokens += output;
            report.cache_read_tokens += usage.cached_input_tokens.unwrap_or(0);
            report.cache_creation_tokens += usage.cache_creation_input_tokens.unwrap_or(0);
        }
        recorder.unanswered.push(Unanswered {
            at: conversation.messages().len(),
            why,
            usage,
            side: None,
        });
    }
}

/// After the agent loop: a model call a plugin made beside the turn's own goes to the run's totals and waits
/// for its trace event at the place the conversation has reached.
fn record_side_calls(
    mut recorder: ResMut<Recorder>,
    mut side: ResMut<SideCalls>,
    agents: Query<&Conversation, With<Agent>>,
) {
    let at = agents
        .iter()
        .next()
        .map_or(0, |conversation| conversation.messages().len());
    for call in side.0.drain(..) {
        {
            let mut report = recorder.report.lock().expect("the run's report");
            report.steps += 1;
            report.prompt_tokens += call.usage.input_tokens.unwrap_or(0);
            report.completion_tokens += call.usage.output_tokens.unwrap_or(0);
            report.cache_read_tokens += call.usage.cached_input_tokens.unwrap_or(0);
            report.cache_creation_tokens += call.usage.cache_creation_input_tokens.unwrap_or(0);
        }
        recorder.unanswered.push(Unanswered {
            at,
            why: call.purpose.to_string(),
            usage: call.usage,
            side: Some(call.reply),
        });
    }
}

/// After the agent loop: notes the tokens of each new reply, then writes every message and every model step
/// that is whole. A step is whole once something follows its tool results or its turn has ended.
fn record(mut recorder: ResMut<Recorder>, agents: Recorded, turns: Query<&TurnChanges>) {
    let Some((conversation, TurnPolicy(policy), active, response, flow_reports, held)) =
        agents.iter().next()
    else {
        return;
    };
    let messages = conversation.messages();
    {
        let mut report = recorder.report.lock().expect("the run's report");
        report.conversation = messages.to_vec();
        report.policy = Some(policy.clone());
        report.outcome = response.and_then(|response| response.outcome.clone());
        report.flow_reports = flow_reports
            .map(|reports| reports.0.clone())
            .unwrap_or_default();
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
    recorder.write_unanswered(messages.len());
    while let Some(message) = messages.get(recorder.written) {
        match message.as_ref() {
            Message::Assistant(reply) => {
                let first = recorder.written + 1;
                let end = first
                    + messages[first..]
                        .iter()
                        .take_while(|next| is_result(next))
                        .count();
                if end == messages.len() && active.is_some() {
                    return;
                }
                recorder.write_step(
                    &reply.content,
                    &messages[first..end],
                    messages.get(end).map(Arc::as_ref),
                );
                recorder.written = end;
                let check = recorder
                    .report
                    .lock()
                    .expect("the run's report")
                    .checks
                    .remove(&end);
                if let Some(message) = check {
                    let mut event = recorder.event("system", message);
                    event.extra = Some(json!({"engine": KERNEL_ENGINE, "public_check": true}));
                    recorder.append(&event);
                }
            }
            Message::User { content } => {
                recorder.write_prompt(user_parts(content).0, policy);
                recorder.written += 1;
            }
            Message::System { .. } => recorder.written += 1,
        }
        recorder.write_unanswered(messages.len());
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
    let choice = crate::kernel_models::provide_driver(
        &mut connector,
        "test-driver",
        "one",
        driver,
        tokio.clone(),
    )?;
    let run = KernelRun {
        config,
        policy,
        flow: None,
        response: None,
        models: Models(connector),
        choice,
        session_id: Some(session_id.to_string()),
    };
    let (session_id, prompt) = (session_id.to_string(), prompt.to_string());
    tokio::task::spawn_blocking(move || run_on_kernel(run, &session_id, &prompt, None, tokio))
        .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_after_a_hold_replaces_the_held_one_and_a_held_reply_stands_when_nothing_follows() {
        let held = vec!["Yes: a velocity 0 note plays at 63.".to_string()];
        let mut report = RunReport {
            held_replies: held.clone(),
            why: Some("the model ended the turn without a message".to_string()),
            ..RunReport::default()
        };
        assert_eq!(
            answer_with_held(&report).0,
            held[0],
            "the model may end with nothing after a hold that asks only for corrections"
        );
        report.answer = Some(
            "Yes: a velocity 0 note plays at 63, unless the editor's floor of 1 applies."
                .to_string(),
        );
        assert_eq!(
            answer_with_held(&report).0,
            "Yes: a velocity 0 note plays at 63, unless the editor's floor of 1 applies.",
            "the reply after the hold is the whole answer, not added to the held one"
        );
        report.answer = None;
        report.last_failed = true;
        let (stopped, outcome) = answer_with_held(&report);
        assert!(
            stopped.starts_with(&held[0]) && stopped.contains("needs you"),
            "a failure after the hold is reported after the reply: {stopped}"
        );
        assert_eq!(outcome.as_deref(), Some(NEEDS_YOU));
        report.last_failed = false;
        report.held_replies = vec!["first draft".to_string(), "second draft".to_string()];
        assert_eq!(
            answer_with_held(&report).0,
            "second draft",
            "of several held replies, the last is the answer"
        );
    }

    #[test]
    fn reserving_reply_space_preserves_input_without_limiting_generation() {
        let local = RequestLimits {
            window: 16_384,
            output: 16_384,
            reserve: 4096,
            remaining: u64::MAX,
            finish_by: None,
            reasoning: None,
            edit_reserve: None,
        };

        assert_eq!(local.allocation(None), (12_288, 16_384));
        assert_eq!(local.allocation(Some(512)), (15_872, 512));
        assert!(local.affords_a_tool_call());

        let limited = RequestLimits {
            output: 1024,
            reserve: 1024,
            remaining: 4096,
            ..local
        };

        assert_eq!(limited.allocation(None), (3072, 1024));
        assert!(!limited.affords_a_tool_call());
    }

    #[test]
    fn late_shell_calls_share_the_final_answer_deadline() {
        assert_eq!(shell_allowance(60, None, 204), 60);
        assert_eq!(shell_allowance(60, Some(205), 100), 60);
        assert_eq!(shell_allowance(60, Some(205), 203), 2);
        assert_eq!(shell_allowance(60, Some(205), 210), 1);
    }

    #[test]
    fn local_deadline_leaves_room_for_submission_across_turns() {
        let local = RequestLimits {
            window: 16_384,
            output: 16_384,
            reserve: 4096,
            remaining: u64::MAX,
            finish_by: Some(505),
            reasoning: None,
            edit_reserve: None,
        };

        assert_eq!(local.timed_output(0), 16_384);
        assert_eq!(local.timed_output(405), 3500);
        assert_eq!(local.timed_output(506), 0);
        assert!(!local.affords_a_tool_call());
    }

    #[test]
    fn a_call_without_a_reasoning_choice_is_sent_at_the_configured_level_and_one_with_a_choice_keeps_it()
     {
        let level = |effort| Some(Reasoning::Effort(effort));
        assert_eq!(
            (
                reasoning_named("low"),
                reasoning_named(" medium\n"),
                reasoning_named("xhigh")
            ),
            (
                level(Effort::Low),
                level(Effort::Medium),
                level(Effort::XHigh)
            )
        );
        assert_eq!(reasoning_named("off"), Some(Reasoning::Off));
        assert_eq!(
            (reasoning_named("none"), reasoning_named("")),
            (None, None),
            "a word Rig has no level for chooses nothing"
        );
        let mut plain = GenerationOptions::default();
        reason_at(&mut plain, level(Effort::Low).as_ref());
        assert_eq!(plain.reasoning, level(Effort::Low));
        let mut off = GenerationOptions::default();
        off.reasoning = Some(Reasoning::Off);
        reason_at(&mut off, level(Effort::Low).as_ref());
        assert_eq!(
            off.reasoning,
            Some(Reasoning::Off),
            "the recovery's and the correction's calls keep asking for no reasoning"
        );
        let mut unset = GenerationOptions::default();
        reason_at(&mut unset, None);
        assert_eq!(
            unset.reasoning, None,
            "without the setting the model's template chooses, as before"
        );
    }

    #[test]
    fn a_run_without_an_answer_is_reported_from_what_it_did() {
        let mut report = RunReport {
            why: Some("the model ended the turn without a message".to_string()),
            steps: 3,
            refusals: 1,
            ..RunReport::default()
        };
        report.touched.insert("src/calc.py".to_string());
        let response = unanswered_response(&report);
        assert!(
            response.contains("needs you")
                && response.contains("the model ended the turn without a message"),
            "{response}"
        );
        assert!(
            response.contains("Files changed: src/calc.py")
                && response.contains("Model steps: 3; calls refused: 1"),
            "{response}"
        );
    }
}
