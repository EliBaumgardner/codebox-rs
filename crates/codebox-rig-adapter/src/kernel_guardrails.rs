//! The harness's guardrails as a plugin on Rig's kernel. Each check acts only on a turn whose policy switched
//! it on: the policy is on the agent, starts as the one the harness was given, and is replaced by the one the
//! project's flow decides when its turn tree runs. A command is judged at Gate from its text. A call that
//! writes named files is previewed on an overlay of the workspace, and the checks read the files as the call
//! would leave them before anything reaches the disk: who may write the path, a block moved by hand, a removed
//! definition that still has callers, and a header that would stop linking in two source files. A call
//! that changed files has its changes kept on the turn, and the C++ checks on the changed lines are added to
//! its result. A turn's proposed ending is held while the stop checks run on the lines the turn changed and on
//! the paths its reply cites: the C++ gates (the harness's own scan, or the project's full gates), and the
//! unit checks the project's flow declares, each measured on those lines and judged by the project's tree.
#![allow(clippy::type_complexity)]

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use codebox_cxx::layout::{GroupModel, divide};
use codebox_guardrails::{
    AgentRole, GuardVerdict, ShellWriteCheck, TestsDelegationGuard, TouchedLinesMap,
    TurnDiffTracker,
};
use codebox_runtime::{
    GUARD_DECLARATION_GROUPS, GUARD_FULL_GATES, GUARD_HEADER_LINK, GUARD_MOVED_BLOCK,
    GUARD_ORPHANED_CALLER, GUARD_POST_EDIT_CHECKS, GUARD_REPLY_PATHS, GUARD_SHELL_WRITES,
    GUARD_STOP_GATES, GUARD_TESTS_DELEGATION,
};
use rig_basics::preview::{Preview, PreviewPlugin, Previewed};
use rig_core::tool::{FileChange, FilesChanged, Scope, Touches};
use rig_ecs::prelude::*;
use rig_harness::services::TokioRuntime;
use serde_json::Value;

use crate::checks::{
    UnitChecks, edit_unit_findings, guardrail_rejection_text, header_link_verdict,
    mutating_refactor_tool, orphaned_caller_verdict, post_edit_findings, refactor_write_refusal,
    stop_findings,
};
use crate::config::HarnessConfig;
use crate::flow_gate::decided_policy;
use crate::kernel_flow::{ProjectFlow, TurnDecision, flow_event};
use crate::kernel_hold::{
    Answer, Applied, Asked, Ending, HoldPlugin, JudgesEnding, TakeEndings, add_to_result, ask,
    ask_again, ask_ending, reply_text, said, take, take_ending,
};
use crate::{TurnPolicyBridge, is_cxx_source_path};

/// Who the guardrails' decisions and feedback are recorded as coming from.
pub const GUARD_AUTHOR: &str = "codebox-guardrails";

/// Both checks append to the edit result. Adding a situation rule must not reorder their messages.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PostEditFeedback;

const HOLD_NAME: &str = "the harness's guardrails";

/// The bundled declaration-group model, read once.
static GROUP_MODEL: LazyLock<Option<GroupModel>> = LazyLock::new(|| GroupModel::bundled().ok());

/// Runs the guardrails a turn's policy switched on. The app provides a `TokioRuntime` and a `ProjectRoot`.
pub struct GuardrailsPlugin {
    settings: Arc<Settings>,
}

struct Settings {
    config: HarnessConfig,
    base: TurnPolicyBridge,
    delegation: TestsDelegationGuard,
}

impl GuardrailsPlugin {
    /// `policy` is the one a turn runs under until the project's flow decides another.
    pub fn new(config: HarnessConfig, policy: TurnPolicyBridge) -> Self {
        let delegation = TestsDelegationGuard::new(config.delegate_owned_paths.clone());
        Self {
            settings: Arc::new(Settings {
                config,
                base: policy,
                delegation,
            }),
        }
    }
}

impl Plugin for GuardrailsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<HoldPlugin>() {
            app.add_plugins(HoldPlugin);
        }
        if !app.is_plugin_added::<PreviewPlugin>() {
            app.add_plugins(PreviewPlugin);
        }
        app.insert_resource(Harness(self.settings.clone()))
            .add_observer(
                |added: On<Add<Agent>>, harness: Res<Harness>, mut commands: Commands| {
                    commands
                        .entity(added.entity)
                        .try_insert(TurnPolicy(harness.0.base.clone()));
                },
            )
            .add_observer(
                |decided: On<Insert<TurnDecision>>,
                 decisions: Query<(&TurnDecision, Option<&BasePolicy>)>,
                 harness: Res<Harness>,
                 mut commands: Commands| {
                    if let Ok((TurnDecision(start), classified)) = decisions.get(decided.entity) {
                        let base = classified.map_or_else(
                            || harness.0.base.clone(),
                            |classified| classified.0.clone(),
                        );
                        let policy = decided_policy(start, base, &harness.0.config);
                        commands
                            .entity(decided.entity)
                            .try_insert(TurnPolicy(policy));
                    }
                },
            )
            .add_observer(|started: On<Add<TurnOf>>, mut commands: Commands| {
                commands
                    .entity(started.entity)
                    .try_insert(TurnChanges::default());
            })
            .add_observer(ask_again::<StopFindings>)
            .add_systems(
                Update,
                (
                    (take::<EditVerdict>, take::<PostEdit>)
                        .after(PollTasks)
                        .before(AgentLoop),
                    (keep_cited, take_ending::<StopFindings>)
                        .chain()
                        .in_set(TakeEndings),
                ),
            )
            .add_systems(
                AgentPass,
                (
                    guard_shell,
                    guard_writes,
                    guard_refactor,
                    ask_edit_verdict,
                    apply_edit_verdict,
                )
                    .in_set(Stage::Gate),
            )
            .add_systems(
                AgentPass,
                (note_changes, apply_post_edit.in_set(PostEditFeedback)).in_set(ReviewSystems::Edit),
            )
            .add_systems(AgentPass, ask_stop_findings.in_set(ReviewSystems::Act));
    }
}

#[derive(Resource, Clone)]
struct Harness(Arc<Settings>);

/// On an agent: the policy its turn runs under, which says whether it may write and which guardrails run.
#[derive(Component, Clone, Debug)]
pub struct TurnPolicy(pub TurnPolicyBridge);

/// On an agent: the policy classified for the message that started its turn, which the project's flow decides
/// from. Without it the flow decides from the policy the harness was given.
#[derive(Component, Clone, Debug)]
pub struct BasePolicy(pub TurnPolicyBridge);

/// On a turn: the files it changed, as they were before it and as it left them, and what its replies were
/// already told at an ending: the citations that are not on disk and the facts a unit check reported.
#[derive(Component, Default)]
pub(crate) struct TurnChanges {
    tracker: TurnDiffTracker,
    reported: HashSet<String>,
}

impl TurnChanges {
    /// The lines the turn added or changed, by file.
    pub(crate) fn touched_lines(&self) -> TouchedLinesMap {
        self.tracker.touched_lines()
    }
}

struct ShellChecked;
struct WriteChecked;
struct RefactorChecked;
struct Noted;

#[derive(Clone)]
struct EditVerdict(GuardVerdict);

#[derive(Clone)]
struct PostEdit(Vec<String>);

#[derive(Clone)]
struct StopFindings {
    findings: Vec<String>,
    told: Vec<String>,
}

impl JudgesEnding for StopFindings {
    const AUTHOR: &'static str = GUARD_AUTHOR;

    fn ending(&self) -> Ending {
        if self.findings.is_empty() {
            Ending::Release
        } else {
            Ending::SendBack(self.findings.join("\n\n"))
        }
    }
}

/// `path` as the checks name a file: from the project's directory when it is inside it.
fn project_path(project_dir: &Path, path: &str) -> PathBuf {
    let given = Path::new(path);
    let root = std::fs::canonicalize(project_dir).unwrap_or_else(|_| project_dir.to_path_buf());
    // Resolve existing parents too, so a new file under a symlink or .. is scoped correctly.
    let absolute = project_dir.join(given);
    let resolved = std::fs::canonicalize(&absolute)
        .or_else(|_| {
            let parent = absolute.parent().unwrap_or(&absolute);
            std::fs::canonicalize(parent)
                .map(|dir| dir.join(absolute.file_name().unwrap_or_default()))
        })
        .unwrap_or(absolute);
    resolved
        .strip_prefix(&root)
        .map(Path::to_path_buf)
        .unwrap_or(resolved)
}

pub(crate) fn shell_verdict(
    config: &HarnessConfig,
    policy: &TurnPolicyBridge,
    tool: &str,
    command: &str,
) -> GuardVerdict {
    if !policy.allow_writes {
        return GuardVerdict::Block {
            rule: "read_only_permission_mode".into(),
            reason: format!("`{tool}` is disabled in ReadOnly mode"),
        };
    }
    if policy.profile.guard_active(GUARD_SHELL_WRITES) {
        let verdict = ShellWriteCheck::for_project(&config.project_dir).check(command);
        if !verdict.is_allow() {
            return verdict;
        }
    }
    let names_tests = command.contains("Tests/") || command.contains("tests/");
    if config.agent_role == AgentRole::Delegate
        && policy.profile.guard_active(GUARD_TESTS_DELEGATION)
        && names_tests
    {
        return GuardVerdict::Block {
            rule: "tests_delegation_guard".into(),
            reason: "delegate shell commands may not target Tests/".into(),
        };
    }
    GuardVerdict::Allow
}

/// Gate: a command is judged from its text on a turn that may not write or that checks shell writes.
fn guard_shell(
    mut calls: Query<
        (Entity, &ToolRequest, &ForAgent, &mut Decision),
        (ReadyToStart, ToolCalls, Without<Applied<ShellChecked>>),
    >,
    policies: Query<&TurnPolicy>,
    harness: Res<Harness>,
    mut commands: Commands,
) {
    for (call, request, &ForAgent(agent), mut decision) in &mut calls {
        commands.entity(call).insert(Applied::<ShellChecked>::new());
        let Ok(TurnPolicy(policy)) = policies.get(agent) else {
            continue;
        };
        let (name, input) = flow_event(&harness.0.config.project_dir, request);
        let Some(command) = input
            .get("command")
            .and_then(Value::as_str)
            .filter(|_| name == "Bash")
        else {
            continue;
        };
        let verdict = shell_verdict(
            &harness.0.config,
            policy,
            request.call.function.name.as_str(),
            command,
        );
        if !verdict.is_allow() {
            decision.decide(
                Decider::plugin(GUARD_AUTHOR),
                Outcome::refused(guardrail_rejection_text(&verdict)),
            );
        }
    }
}

/// Gate: a call that writes named files is refused on a turn that may not write, and previewed on a turn
/// with a check that reads the files as the call would leave them.
fn guard_writes(
    mut calls: Query<
        (Entity, &Footprint, &ForAgent, &mut Decision),
        (ReadyToStart, ToolCalls, Without<Applied<WriteChecked>>),
    >,
    policies: Query<&TurnPolicy>,
    mut commands: Commands,
) {
    for (call, footprint, &ForAgent(agent), mut decision) in &mut calls {
        commands.entity(call).insert(Applied::<WriteChecked>::new());
        let Footprint(Touches::Writes(Scope::Paths(_))) = footprint else {
            continue;
        };
        let Ok(TurnPolicy(policy)) = policies.get(agent) else {
            continue;
        };
        if !policy.allow_writes {
            let verdict = GuardVerdict::Block {
                rule: "read_only_permission_mode".into(),
                reason: format!(
                    "Write blocked in {:?} permission mode",
                    policy.permission_mode
                ),
            };
            decision.decide(
                Decider::plugin(GUARD_AUTHOR),
                Outcome::refused(guardrail_rejection_text(&verdict)),
            );
            continue;
        }
        if [
            GUARD_TESTS_DELEGATION,
            GUARD_MOVED_BLOCK,
            GUARD_ORPHANED_CALLER,
            GUARD_HEADER_LINK,
        ]
        .iter()
        .any(|guard| policy.profile.guard_active(guard))
        {
            commands.entity(call).insert(Preview);
        }
    }
}

/// Gate: a `refactor.*` command that changes files is refused on a turn that may not write.
fn guard_refactor(
    mut calls: Query<
        (Entity, &ToolRequest, &ForAgent, &mut Decision),
        (ReadyToStart, ToolCalls, Without<Applied<RefactorChecked>>),
    >,
    policies: Query<&TurnPolicy>,
    mut commands: Commands,
) {
    for (call, request, &ForAgent(agent), mut decision) in &mut calls {
        commands
            .entity(call)
            .insert(Applied::<RefactorChecked>::new());
        let Ok(TurnPolicy(policy)) = policies.get(agent) else {
            continue;
        };
        if policy.allow_writes || request.call.function.name.as_str() != "refactor_tool" {
            continue;
        }
        if let Some(command) =
            mutating_refactor_tool(&Value::Object(request.call.function.arguments.clone()))
        {
            decision.decide(
                Decider::plugin(GUARD_AUTHOR),
                Outcome::refused(refactor_write_refusal(&command)),
            );
        }
    }
}

/// The checks on what a call would leave on disk: who may write the path, a block moved by hand, a removed
/// C++ definition that still has callers, and a header that linked before the call and would not after it.
fn edit_verdict(
    settings: &Settings,
    policy: &TurnPolicyBridge,
    changes: &[FileChange],
) -> GuardVerdict {
    for change in changes {
        let rel = project_path(&settings.config.project_dir, &change.path);
        let pre = change.before_text.as_deref();
        let post = change.after_text();
        // Permission and delegation still apply everywhere. Project-specific
        // transformations have no jurisdiction over an external scratch file.
        let inside = !rel.is_absolute();
        let verdict = policy.pre_tool_guard(
            settings.config.agent_role,
            &rel,
            pre.filter(|_| inside),
            post.as_deref(),
            &settings.delegation,
        );
        if !verdict.is_allow() {
            return verdict;
        }
        if !inside {
            continue;
        }
        if policy.profile.guard_active(GUARD_ORPHANED_CALLER)
            && let (Some(pre), Some(post)) = (pre, post.as_deref())
        {
            let verdict = orphaned_caller_verdict(&settings.config.project_dir, &rel, pre, post);
            if !verdict.is_allow() {
                return verdict;
            }
        }
        if policy.profile.guard_active(GUARD_HEADER_LINK)
            && let (Some(pre), Some(post)) = (pre, post.as_deref())
        {
            let verdict = header_link_verdict(&settings.config.project_dir, &rel, pre, post);
            if !verdict.is_allow() {
                return verdict;
            }
        }
    }
    GuardVerdict::Allow
}

/// Gate: a previewed call waits while the checks read what it would leave on disk.
fn ask_edit_verdict(
    calls: Query<
        (Entity, &Previewed, &ForAgent),
        (ReadyToStart, ToolCalls, Without<Asked<EditVerdict>>),
    >,
    policies: Query<&TurnPolicy>,
    harness: Res<Harness>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    for (call, previewed, &ForAgent(agent)) in &calls {
        let (Ok(changes), Ok(TurnPolicy(policy))) = (&previewed.0, policies.get(agent)) else {
            continue;
        };
        let (settings, policy, changes) = (harness.0.clone(), policy.clone(), changes.clone());
        ask::<EditVerdict, _, _>(&mut commands, call, &tokio, &wake, HOLD_NAME, async move {
            tokio::task::spawn_blocking(move || {
                EditVerdict(edit_verdict(&settings, &policy, &changes))
            })
            .await
        });
    }
}

/// Gate: a call a check turned down is answered with the check's reason, so nothing reaches the disk.
fn apply_edit_verdict(
    mut calls: Query<
        (Entity, &Answer<EditVerdict>, &mut Decision),
        (ReadyToStart, ToolCalls, Without<Applied<EditVerdict>>),
    >,
    mut commands: Commands,
) {
    for (call, answer, mut decision) in &mut calls {
        commands.entity(call).insert(Applied::<EditVerdict>::new());
        let reason = match &answer.0 {
            Ok(EditVerdict(verdict)) if verdict.is_allow() => continue,
            Ok(EditVerdict(verdict)) => guardrail_rejection_text(verdict),
            Err(failure) => {
                format!("BLOCKED [guardrails]: the change could not be checked: {failure}")
            }
        };
        decision.decide(Decider::plugin(GUARD_AUTHOR), Outcome::refused(reason));
    }
}

/// Opens the blank lines between the declaration groups the bundled model is sure of, in the runs the turn
/// wrote in one file, keeps that change on the turn, and says what it did and which lines it was not sure of.
/// `None` when the file is left as it is and nothing is in doubt.
fn open_declaration_groups(
    tracker: &mut TurnDiffTracker,
    rel: &Path,
    path: &Path,
    written: &str,
) -> Option<String> {
    let model = GROUP_MODEL.as_ref()?;
    let touched: HashSet<usize> = tracker.touched_lines().get(rel)?.iter().copied().collect();
    let divided = divide(written, model, Some(&touched)).ok()?;
    let now_at = |line: usize| {
        line + divided
            .opened
            .iter()
            .filter(|opened| **opened <= line)
            .count()
    };
    let listed = |lines: Vec<usize>| {
        lines
            .into_iter()
            .map(|line| now_at(line).to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut notes = Vec::new();
    if !divided.opened.is_empty() {
        std::fs::write(path, &divided.source).ok()?;
        tracker.record_edit(rel, written, &divided.source);
        notes.push(format!(
            "[DECLARATION_GROUPS] The harness put a blank line above line {} of {} and realigned the group on each side of it. The line numbers are the file's as it now stands: read those lines again before you edit them.",
            listed(divided.opened.clone()),
            rel.display()
        ));
    }
    if !divided.unsure.is_empty() {
        notes.push(format!(
            "[DECLARATION_GROUPS] The harness could not tell whether line {} of {} starts a new group of declarations. Put a blank line above each of those lines whose declaration does not share a name word, an initializer call or one idea with the declaration above it, and leave the others.",
            listed(divided.unsure.iter().map(|pair| pair.line).collect()),
            rel.display()
        ));
    }
    (!notes.is_empty()).then(|| notes.join("\n\n"))
}

/// Review: the files a call changed are kept on its turn, and the result waits while the checks the turn's
/// policy names run: the C++ checks on the lines the turn changed in those files, and the project's unit checks
/// on the lines this call wrote, so the agent hears of a fact in the result of the edit that wrote it.
#[allow(
    clippy::too_many_arguments,
    reason = "an ECS system: each argument is a query or resource the scheduler supplies"
)]
fn note_changes(
    mut calls: Query<
        (Entity, &Published, &mut Outcome, &ForAgent),
        (ReadyToSettle, ToolCalls, Without<Applied<Noted>>),
    >,
    agents: Query<(&TurnPolicy, &ActiveTurn)>,
    mut turns: Query<&mut TurnChanges>,
    harness: Res<Harness>,
    flow: Option<Res<ProjectFlow>>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    for (call, published, mut outcome, &ForAgent(agent)) in &mut calls {
        commands.entity(call).insert(Applied::<Noted>::new());
        let Ok(Some(FilesChanged(changes))) = published.0.get::<FilesChanged>() else {
            continue;
        };
        let Ok((TurnPolicy(policy), active)) = agents.get(agent) else {
            continue;
        };
        let Ok(mut turn) = turns.get_mut(active.turn()) else {
            continue;
        };
        let project = harness.0.config.project_dir.clone();
        let failed = said(&outcome).1;
        let grouping = !failed && policy.profile.guard_active(GUARD_DECLARATION_GROUPS);
        let unit_checks =
            UnitChecks::of(policy, flow.as_deref().map(|flow| &flow.0)).filter(|_| !failed);
        let (mut checked, mut grouped, mut this_call) =
            (Vec::new(), Vec::new(), TurnDiffTracker::new());
        for change in &changes {
            let rel = project_path(&project, &change.path);
            // Keep outside tool calls in the trace. The project gates and diff
            // must describe the project, even if a scratch file is later deleted.
            if rel.is_absolute() {
                continue;
            }
            let Some(post) = change
                .after_text()
                .or_else(|| std::fs::read_to_string(&change.path).ok())
            else {
                continue;
            };
            let before = change.before_text.as_deref().unwrap_or_default();
            turn.tracker.record_edit(&rel, before, &post);
            if is_cxx_source_path(&rel) {
                if grouping {
                    grouped.extend(open_declaration_groups(
                        &mut turn.tracker,
                        &rel,
                        Path::new(&change.path),
                        &post,
                    ));
                }
                if unit_checks.is_some() {
                    this_call.record_edit(
                        &rel,
                        before,
                        &std::fs::read_to_string(&change.path).unwrap_or(post),
                    );
                }
                checked.push(rel);
            }
        }
        let grouped: Vec<&str> = grouped.iter().map(String::as_str).collect();
        add_to_result(&mut outcome, &grouped);
        let gated = !failed
            && policy.profile.guard_active(GUARD_POST_EDIT_CHECKS)
            && policy.cxx_backend_enabled;
        let touched = turn.tracker.touched_lines();
        let files: Vec<(PathBuf, Vec<usize>)> = checked
            .into_iter()
            .filter(|_| gated)
            .filter_map(|rel| touched.get(&rel).cloned().map(|lines| (rel, lines)))
            .collect();
        let written = this_call.touched_lines();
        let unit_checks = unit_checks.filter(|_| !written.is_empty());
        if files.is_empty() && unit_checks.is_none() {
            continue;
        }
        let settings = harness.0.clone();
        let keeps_inline = policy.profile.guard_active(GUARD_HEADER_LINK);
        ask::<PostEdit, _, _>(&mut commands, call, &tokio, &wake, HOLD_NAME, async move {
            let mut notes = Vec::new();
            for (rel, lines) in files {
                let shown = rel.to_string_lossy().into_owned();
                if let Some(note) =
                    post_edit_findings(&project, &rel, lines, &shown, keeps_inline).await
                {
                    notes.push(note.trim_start().to_string());
                }
            }
            if let Some(checks) = &unit_checks {
                notes.extend(edit_unit_findings(checks, &settings.config, &written).await);
            }
            Ok::<_, String>(PostEdit(notes))
        });
    }
}

/// Review: the checks' findings on a call's changes are added to its result.
fn apply_post_edit(
    mut calls: Query<
        (Entity, &Answer<PostEdit>, &mut Outcome),
        (ReadyToSettle, ToolCalls, Without<Applied<PostEdit>>),
    >,
    mut commands: Commands,
) {
    for (call, answer, mut outcome) in &mut calls {
        commands.entity(call).insert(Applied::<PostEdit>::new());
        if let Ok(PostEdit(notes)) = &answer.0 {
            let notes: Vec<&str> = notes.iter().map(String::as_str).collect();
            add_to_result(&mut outcome, &notes);
        }
    }
}

/// Review: an answered turn's ending waits while the stop checks its policy switched on run.
fn ask_stop_findings(
    turns: Query<
        (Entity, &TurnOutcome, &TurnOf, &TurnChanges),
        (Without<Settled>, Without<Asked<StopFindings>>),
    >,
    policies: Query<&TurnPolicy>,
    harness: Res<Harness>,
    flow: Option<Res<ProjectFlow>>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    for (turn, outcome, &TurnOf(agent), changes) in &turns {
        let TurnOutcome::Answered(message) = outcome else {
            continue;
        };
        let Ok(TurnPolicy(policy)) = policies.get(agent) else {
            continue;
        };
        let unit_checks = UnitChecks::of(policy, flow.as_deref().map(|flow| &flow.0));
        let named = [GUARD_STOP_GATES, GUARD_FULL_GATES, GUARD_REPLY_PATHS]
            .iter()
            .any(|check| policy.profile.guard_active(check));
        if !named && unit_checks.is_none() {
            commands.entity(turn).insert(Asked::<StopFindings>::new());
            continue;
        }
        let (policy, settings, reply) = (policy.clone(), harness.0.clone(), reply_text(message));
        let (touched, known) = (changes.tracker.touched_lines(), changes.reported.clone());
        ask_ending::<StopFindings, _, _>(
            &mut commands,
            turn,
            &tokio,
            &wake,
            HOLD_NAME,
            async move {
                let mut reported = known.clone();
                let findings = stop_findings(
                    &policy,
                    &settings.config,
                    touched,
                    unit_checks.as_ref(),
                    &reply,
                    &mut reported,
                )
                .await;
                let told = reported.difference(&known).cloned().collect();
                Ok::<_, String>(StopFindings { findings, told })
            },
        );
    }
}

/// Before the loop: what a reply was told about is kept on its turn, so it is told once.
fn keep_cited(
    holds: Query<
        (&HoldOf, &Done<Result<StopFindings, String>>),
        Added<Done<Result<StopFindings, String>>>,
    >,
    mut turns: Query<&mut TurnChanges>,
) {
    for (held, done) in &holds {
        if let (Ok(found), Ok(mut changes)) = (&done.0, turns.get_mut(held.0)) {
            changes.reported.extend(found.told.iter().cloned());
        }
    }
}
