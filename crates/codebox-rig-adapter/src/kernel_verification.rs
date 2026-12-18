//! Boundary cases of a C++ header that the model that wrote the edit did not choose. A turn's own check of
//! its edit (the recovery's `Boundary check:` line) is written by the reply that made the edit, so it tests
//! the inputs that reply thought of: on 2026-12-14 two wrong `midpoint_floor` submissions passed the
//! boundary checks they had stated for themselves. On a turn whose policy names `boundary_cases` and that
//! may write, the first call that changes a C++ header waits while this plugin asks the agent's model once,
//! in a call of its own, for cases: calls of the header's functions and the values the user's request
//! requires them to return. That call is sent the user's request and the header reduced to its declarations,
//! so it sees no function body, is offered no tool and asks for no reasoning. Its reply never enters the
//! conversation; its tokens come off the episode's budget and are one event of the trace. The harness
//! compiles the cases against the header as the edit left it and runs each one on its own, and the cases
//! that do not hold go on the edit's result with what the call returned, as counterexamples the model reads
//! before its next step. When none of a reply's cases compiles against a header that itself compiles, the
//! model is asked once more with the compiler's first error (on 2026-12-14 half the derivations for a function with an `int&` parameter passed
//! it a literal). A case that does not hold is also run against the header as it was before the
//! turn's first edit of it, and the result says what the call returned then: a call that returned the
//! expected value before the turn was broken by the turn, and one that returns what it always returned is
//! a fault the turn has not fixed or a case that states a wrong value. Every later change of that header in
//! the turn runs the same cases again, so a correction is shown to hold or not. Nothing sends the turn back
//! for them: a case may state a wrong value, and the result says how to tell. The turn's model call that
//! follows a result with a case that does not hold asks for no reasoning, at most `MAX_CORRECTIONS` times a
//! turn, so the output limit of one reply is spent on the correction: on 2026-12-14 the three live turns
//! whose call after counterexamples reasoned each spent that whole reply reasoning and ended with no edit.
//! Without the limit one live turn made twelve edits against cases that were right, none of which made
//! them all hold, and spent 109,497 tokens (`ongoing-issues/cpp-evaluator-at-floor.md` has both runs).
#![allow(clippy::type_complexity)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use codebox_cxx::{BoundaryCase, CaseResult, declarations_only, run_boundary_cases};
use codebox_runtime::GUARD_BOUNDARY_CASES;
use rig_core::completion::message::{AssistantContent, Message};
use rig_core::completion::{CompletionRequest, OnUnsupported, Reasoning};
use rig_core::tool::FilesChanged;
use rig_ecs::prelude::*;
use rig_harness::services::{ProjectRoot, TokioRuntime};

use crate::checks::is_cxx_header_path;
use crate::kernel_guardrails::TurnPolicy;
use crate::kernel_hold::{Answer, Applied, Asked, add_to_result, ask, said, take};
use crate::kernel_response::{is_request, request_text};
use crate::kernel_run::{RequestLimits, SideCall, SideCalls};

/// How the report of the boundary cases on an edit's result starts.
pub const CASES_MARK: &str = "[BOUNDARY_CASES]";

/// How a line of the derivation's reply that states one case starts.
pub const CASE_LINE: &str = "Case:";

/// What stands between a case's call and its expected value.
pub const CASE_ARROW: &str = "=>";

/// The purpose the derivation's model call is made for, as the effect and the trace name it.
pub const DERIVATION_PURPOSE: &str = "boundary_cases";

/// The most cases of one reply that are run.
pub const MAX_CASES: usize = 8;

/// The most model calls of one turn that are asked for no reasoning because they follow failing cases. Two
/// and no limit were run live on 2026-12-14, six attempts each: two gave one pass and 125,485 tokens, no
/// limit gave none and 257,461.
pub const MAX_CORRECTIONS: usize = 2;

/// The longest declarations a derivation is sent, in bytes: a header past this is not checked.
const MAX_DECLARATION_BYTES: usize = 8 * 1024;

/// How much of what a stopped run said a counterexample quotes.
const FAULT_BYTES: usize = 300;

const HOLD_NAME: &str = "the boundary cases";

/// Runs boundary cases the model that edited a header did not choose, and reports the ones that fail.
pub struct VerificationPlugin;

impl Plugin for VerificationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            take::<CaseReport>.after(PollTasks).before(AgentLoop),
        )
        .add_systems(
            AgentPass,
            (ask_cases, apply_cases).in_set(ReviewSystems::Edit),
        )
        .add_systems(
            AgentPass,
            correct_without_reasoning.in_set(PrepareSystems::Edit),
        )
        .add_observer(take_derivation);
    }
}

struct Reported;

/// The cases of one header and the header's text before the turn's first edit of it, when it had one.
#[derive(Clone, Default)]
struct HeaderCases {
    cases: Vec<BoundaryCase>,
    original: Option<String>,
    /// What the derivation was asked.
    prompt: String,
    /// Whether the derivation was asked a second time because no case of its first reply compiled.
    again: bool,
}

/// On a turn: the cases of each header it changed, by the header's path from the project's folder. A header
/// with no cases was asked about and gave none, and is not asked about again.
#[derive(Component, Default)]
struct Derived(BTreeMap<PathBuf, HeaderCases>);

/// On the model call that derives a header's cases: the edit it holds and the header as that edit left it.
#[derive(Component)]
struct Deriving {
    /// The tool call whose result waits for the cases.
    call: Entity,
    /// The hold that keeps that call from settling until this one answered.
    hold: Entity,
    /// The header, from the project's folder.
    rel: PathBuf,
    /// The header's text as the edit left it.
    post: String,
    /// The header's text before the edit, when the edit did not create it.
    original: Option<String>,
    /// What the header's first derivation was asked.
    prompt: String,
    /// Whether this is the second derivation of the header.
    again: bool,
}

/// What the run of a header's cases found, as the edit's result carries it; `None` when no case ran.
#[derive(Clone)]
struct CaseReport {
    note: Option<String>,
    /// Whether a case that ran does not hold.
    failing: bool,
    /// The compiler's first error, when there were cases and none compiled.
    uncompiled: Option<String>,
    rel: PathBuf,
    /// The header as the edit left it.
    post: String,
}

/// On a turn: whether its last report of cases had one that does not hold and no model call followed it
/// yet, and how many of its model calls were asked for no reasoning for that.
#[derive(Component, Default)]
struct Correcting {
    owed: bool,
    asked: usize,
}

/// What the derivation is asked: the user's request, the header's declarations, and the exact lines wanted.
pub fn derivation_prompt(request: &str, rel: &Path, declarations: &str) -> String {
    let shown = rel.display();
    format!(
        "You write test cases for the C++ header `{shown}` from a user's request. You are shown the header's declarations and no function body, so every expected value comes from what the request says a function must do, never from how a function is written.\n\n\
         The user's request is: \"{}\"\n\n\
         The declarations of `{shown}` are:\n```cpp\n{}\n```\n\n\
         Write a reply of at most {MAX_CASES} lines, each of this exact form, and write nothing else:\n\
         {CASE_LINE} <call> {CASE_ARROW} <expected>\n\
         `<call>` is one C++ expression that calls a function declared above with literal arguments. When a case needs an object or more than one statement, write `<call>` as a lambda that is called at once and returns the value under test: `[] {{ Counter counter; counter.add(2); return counter.total(); }}()`. The lambda takes no parameter. A function that writes through a reference or a pointer parameter cannot be passed a literal there: declare the variable inside the lambda, and return one comparison that covers both what the function returned and what it wrote, with `true` as the expected value: `[] {{ int out = 7; bool ok = to_number(\"x\", out); return !ok && out == 7; }}() {CASE_ARROW} true`. `<expected>` is one C++ expression for the exact value the request requires that call to return. It may be arithmetic on constants, such as `INT_MAX / 2`, and it never calls a function of `{shown}`. The harness includes `{shown}`, <climits>, <cmath>, <cstdint>, <limits>, <string> and <vector>, and compiles and runs each line as `auto got = (<call>); const decltype(got) want = <expected>;` followed by a comparison of `got` with `want`.\n\
         Choose the inputs where a wrong function is most likely to return a wrong value: the smallest and the largest value of each argument's type (write them as `INT_MIN`, `INT_MAX` and the like), zero, negative values, the values on each side of every point where the result changes, and empty input where an argument can be empty. Include one ordinary input.\n\
         Write a case only when the request itself states, in words or in numbers, what that call must return, and you have worked the value out exactly. A wrong expected value is worse than a missing case: leave out every case you are not certain of. When the request asks to keep what a function does as it is (a move, a rename, a fix of linkage or of an include, a refactor), the request does not state that function's values and you cannot see them: write no case for that function. Write no case whose input the request does not cover, such as an overflow or a null pointer the request says nothing about. When no case is left, write the one line `No cases`.\n\
         When the function returns a floating-point value, write the call as a comparison within a tolerance and the expected value as `true`: `{CASE_LINE} std::abs(mean(1.0, 2.0) - 1.5) < 1e-9 {CASE_ARROW} true`.\n\
         An example of the form, for a function `int half(int)` that a request says must round toward zero: `{CASE_LINE} half(-7) {CASE_ARROW} -3`",
        request.trim(),
        declarations.trim()
    )
}

/// The derivation's request: the prompt as the one message, no tool, no reasoning, and at most `max_tokens`
/// of reply when the run limits one. A model that cannot switch reasoning off is sent it without that option.
pub fn derivation_request(
    request: &str,
    rel: &Path,
    declarations: &str,
    max_tokens: Option<u64>,
) -> CompletionRequest {
    prompt_request(derivation_prompt(request, rel, declarations), max_tokens)
}

/// What a derivation is asked the second time: what it was asked, the cases it replied with, and the
/// compiler's first error on them.
pub fn retry_prompt(prompt: &str, cases: &[BoundaryCase], error: &str) -> String {
    let replied: Vec<String> = cases
        .iter()
        .map(|case| format!("{CASE_LINE} {} {CASE_ARROW} {}", case.call, case.expected))
        .collect();
    format!(
        "{prompt}\n\nAn earlier reply to this was:\n{}\nNone of its cases compiled. For the first one the compiler said: {error}\nWrite the reply again, in the same form, so that every case compiles.",
        replied.join("\n")
    )
}

fn prompt_request(prompt: String, max_tokens: Option<u64>) -> CompletionRequest {
    let mut built = CompletionRequest::new(Message::user(prompt));
    built.max_tokens = max_tokens;
    built.options.reasoning = Some(Reasoning::Off);
    built.options.on_unsupported = Some(OnUnsupported::Ignore);
    built
}

/// The cases a derivation's reply states: each line that holds a call and an expected value around `=>`,
/// with or without `Case:` before them (C++ has no `=>`, so such a line is a case and nothing else), without
/// the list marker, the backticks or the semicolon a model may add, the first `MAX_CASES` of them, and a
/// call only once.
pub fn cases_of(reply: &str) -> Vec<BoundaryCase> {
    let bare = |text: &str| {
        text.trim_matches(|c: char| c.is_whitespace() || c == '`')
            .trim_end_matches(|c: char| c.is_whitespace() || c == '`' || c == ';')
            .to_string()
    };
    let mut cases: Vec<BoundaryCase> = Vec::new();
    for line in reply.lines() {
        let line = line
            .trim()
            .trim_start_matches(|c: char| {
                c == '-' || c == '*' || c == '`' || c.is_ascii_digit() || c == '.' || c == ')'
            })
            .trim_start();
        let Some((call, expected)) = line
            .strip_prefix(CASE_LINE)
            .unwrap_or(line)
            .split_once(CASE_ARROW)
        else {
            continue;
        };
        let case = BoundaryCase {
            call: bare(call),
            expected: bare(expected),
        };
        if case.call.is_empty()
            || case.expected.is_empty()
            || cases.iter().any(|seen| seen.call == case.call)
        {
            continue;
        }
        cases.push(case);
        if cases.len() == MAX_CASES {
            break;
        }
    }
    cases
}

/// The start of what a stopped run said, on one line.
fn fault_start(said: &str) -> String {
    let mut end = said.len().min(FAULT_BYTES);
    while !said.is_char_boundary(end) {
        end -= 1;
    }
    said[..end].split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The compiler's first error on a header's cases, when there are cases and none of them compiled.
fn first_error(results: &[CaseResult]) -> Option<String> {
    let whys: Vec<&String> = results
        .iter()
        .filter_map(|result| {
            if let CaseResult::NotRun(why) = result {
                Some(why)
            } else {
                None
            }
        })
        .collect();
    let first = whys
        .first()
        .filter(|why| whys.len() == results.len() && why.contains("did not compile"))?;
    let line = first
        .lines()
        .find_map(|line| line.split_once("error:").map(|(_, said)| said))
        .unwrap_or(first);
    Some(fault_start(line))
}

/// What a failing case's line says of the header before the turn: nothing when the case did not run against it.
fn before_clause(now: &CaseResult, before: Option<&CaseResult>) -> &'static str {
    match (now, before) {
        (_, Some(CaseResult::Held)) => {
            " Before this turn's edits the call returned the expected value: an edit of this turn broke it."
        }
        (CaseResult::Differs(returned), Some(CaseResult::Differs(earlier)))
            if returned == earlier =>
        {
            " Before this turn's edits the call returned the same value."
        }
        (CaseResult::Faulted(_), Some(CaseResult::Faulted(_))) => {
            " Before this turn's edits the call did not return a value either."
        }
        (_, Some(CaseResult::Differs(_) | CaseResult::Faulted(_))) => {
            " Before this turn's edits the call did not return the expected value either."
        }
        (_, Some(CaseResult::NotRun(_)) | None) => "",
    }
}

/// What the edit's result says of the cases: how many of those that ran hold, each one that does not with
/// what its call returned now and, from `before`, against the header as it was before the turn, and how to
/// tell a wrong function from a wrong case. `None` when no case ran.
pub fn cases_note(
    rel: &Path,
    cases: &[BoundaryCase],
    results: &[CaseResult],
    before: Option<&[CaseResult]>,
) -> Option<String> {
    let shown = rel.display();
    let ran = results
        .iter()
        .filter(|result| !matches!(result, CaseResult::NotRun(_)))
        .count();
    if ran == 0 {
        return None;
    }
    let failing: Vec<String> = cases
        .iter()
        .zip(results)
        .enumerate()
        .filter_map(|(index, (case, result))| {
            let earlier = before_clause(result, before.and_then(|before| before.get(index)));
            match result {
                CaseResult::Differs(returned) => Some(format!("- `{}` returned `{returned}`. The case expects `{}`.{earlier}", case.call, case.expected)),
                CaseResult::Faulted(why) => Some(format!("- `{}` did not return a value. The case expects `{}`. The run stopped with: {}.{earlier}", case.call, case.expected, fault_start(why).trim_end_matches('.'))),
                CaseResult::Held | CaseResult::NotRun(_) => None,
            }
        })
        .collect();
    let source = format!(
        "{CASES_MARK} A separate model call wrote boundary cases for `{shown}` from the user's request. It was shown the declarations of `{shown}` and not your code. The harness compiled each case against `{shown}` as your edit left it and ran it."
    );
    if failing.is_empty() {
        return Some(format!("{source} All {ran} cases hold."));
    }
    Some(format!(
        "{source} {} of {ran} cases hold. These {} do not:\n{}\nFor each case listed, work out from the user's request the value that call must return. When the function does not return that value, the function is wrong for that input: correct it with one more `edit` call on `{shown}`. When the function already returns that value and the case expects another, the case is wrong: leave the function as it is for that case, and name the case and that value in your reply to the user.",
        ran - failing.len(),
        failing.len(),
        failing.join("\n")
    ))
}

/// The folders a header's own includes are looked for in: its folder and the project's.
fn include_dirs(project: &Path, rel: &Path) -> Vec<PathBuf> {
    let folder = project
        .join(rel)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| project.to_path_buf());
    vec![folder, project.to_path_buf()]
}

/// One run of a header's cases: the header's path, its text as the edit left it, its cases, and whether
/// the cases are fresh from the header's first derivation.
struct CaseRun {
    rel: PathBuf,
    post: String,
    header: HeaderCases,
    fresh: bool,
}

/// Holds `call` while the cases are compiled against `post` and run off the main thread. When one does not
/// hold and the header has an `original`, the cases are run against that too. When the cases are `fresh`
/// and none compiled, the report carries the compiler's first error, unless the header as the edit left it
/// does not compile either: then the fault is the edit's.
fn run_cases(
    commands: &mut Commands,
    call: Entity,
    tokio: &TokioRuntime,
    wake: &Wake,
    project: &Path,
    run: CaseRun,
) {
    let CaseRun {
        rel,
        post,
        header,
        fresh,
    } = run;
    let includes = include_dirs(project, &rel);
    ask::<CaseReport, _, _>(commands, call, tokio, wake, HOLD_NAME, async move {
        tokio::task::spawn_blocking(move || {
            let name = rel
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let results = run_boundary_cases(&name, &post, &includes, &header.cases);
            let failed = results
                .iter()
                .any(|result| matches!(result, CaseResult::Differs(_) | CaseResult::Faulted(_)));
            let before = header
                .original
                .as_deref()
                .filter(|original| failed && *original != post)
                .map(|original| run_boundary_cases(&name, original, &includes, &header.cases));
            let uncompiled = first_error(&results).filter(|_| fresh).filter(|_| {
                let probe = [BoundaryCase {
                    call: "0".to_string(),
                    expected: "0".to_string(),
                }];
                matches!(
                    run_boundary_cases(&name, &post, &includes, &probe).first(),
                    Some(CaseResult::Held)
                )
            });
            CaseReport {
                note: cases_note(&rel, &header.cases, &results, before.as_deref()),
                failing: failed,
                uncompiled,
                rel,
                post,
            }
        })
        .await
    });
}

/// Review: a call that changed a C++ header, on a turn whose policy names `boundary_cases` and that may
/// write, waits for the header's cases. The turn's first such call of a header waits while the cases are
/// derived, when the episode's budget has room for the call, and then while they run; a later one waits
/// while the cases the turn already has run again. A call that changed several headers is checked for the
/// first one.
#[allow(clippy::too_many_arguments)]
fn ask_cases(
    calls: Query<
        (Entity, &Published, &Outcome, &ForAgent),
        (ReadyToSettle, ToolCalls, Without<Asked<CaseReport>>),
    >,
    agents: Query<(&ActiveTurn, &Conversation, &TurnPolicy)>,
    turns: Query<&Derived>,
    project: Res<ProjectRoot>,
    limits: Option<Res<RequestLimits>>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    for (call, published, outcome, &ForAgent(agent)) in &calls {
        let Ok((active, conversation, TurnPolicy(policy))) = agents.get(agent) else {
            continue;
        };
        if !policy.profile.guard_active(GUARD_BOUNDARY_CASES)
            || !policy.allow_writes
            || said(outcome).1
        {
            continue;
        }
        let Ok(Some(FilesChanged(changes))) = published.0.get::<FilesChanged>() else {
            continue;
        };
        let root = std::fs::canonicalize(&project.0).unwrap_or_else(|_| project.0.clone());
        let header = changes.iter().find_map(|change| {
            let full = std::fs::canonicalize(&change.path).ok()?;
            let rel = full.strip_prefix(&root).ok()?.to_path_buf();
            let post = change
                .after_text()
                .or_else(|| std::fs::read_to_string(&full).ok())?;
            is_cxx_header_path(&rel).then(|| (rel, post, change.before_text.clone()))
        });
        let Some((rel, post, original)) = header else {
            continue;
        };
        let turn = active.turn();
        commands.entity(call).insert(Asked::<CaseReport>::new());
        if let Some(header) = turns.get(turn).ok().and_then(|derived| derived.0.get(&rel)) {
            if !header.cases.is_empty() {
                run_cases(
                    &mut commands,
                    call,
                    &tokio,
                    &wake,
                    &project.0,
                    CaseRun {
                        rel,
                        post,
                        header: header.clone(),
                        fresh: false,
                    },
                );
            }
            continue;
        }
        let affordable = limits
            .as_ref()
            .is_none_or(|limits| limits.affords_a_tool_call());
        let declarations = declarations_only(&post)
            .ok()
            .filter(|stated| !stated.trim().is_empty() && stated.len() <= MAX_DECLARATION_BYTES);
        let messages = conversation.messages();
        let request = messages
            .iter()
            .rev()
            .find(|message| is_request(message))
            .map(|message| request_text(message))
            .unwrap_or_default();
        let (Some(declarations), true, false) =
            (declarations, affordable, request.trim().is_empty())
        else {
            continue;
        };
        let prompt = derivation_prompt(&request, &rel, &declarations);
        let asked = prompt_request(
            prompt.clone(),
            limits.as_ref().map(|limits| limits.reply_tokens()),
        );
        let hold = commands.spawn((HoldOf(call), Name::new(HOLD_NAME))).id();
        commands.spawn((
            Name::new(HOLD_NAME),
            Deriving {
                call,
                hold,
                rel,
                post,
                original,
                prompt,
                again: false,
            },
            ModelRequest::new(asked),
            Effect::default().with_purpose(DERIVATION_PURPOSE),
            ForAgent(agent),
            CallOf(turn),
        ));
    }
}

/// When the derivation's model call settles: its tokens are charged to the run, the cases its reply states
/// are kept on the turn for the header with the header's text before the edit, the edit's hold is let go,
/// and the edit waits again while the cases run. A call that failed, or a reply with no case, leaves the
/// header with none.
#[allow(clippy::too_many_arguments)]
fn take_derivation(
    settled: On<Add<Settled>>,
    calls: Query<(&Deriving, &Outcome, &CallOf)>,
    mut turns: Query<Option<&mut Derived>>,
    project: Res<ProjectRoot>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut side: Option<ResMut<SideCalls>>,
    mut limits: Option<ResMut<RequestLimits>>,
    mut commands: Commands,
) {
    let Ok((deriving, outcome, &CallOf(turn))) = calls.get(settled.entity) else {
        return;
    };
    let reply = outcome.completion();
    let text: String = reply
        .map(|reply| {
            reply
                .choice
                .iter()
                .filter_map(|block| match block {
                    AssistantContent::Text(text) => Some(text.text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    if let Some(reply) = reply {
        if let Some(limits) = limits.as_deref_mut() {
            limits.spend(&reply.usage);
        }
        if let Some(side) = side.as_deref_mut() {
            side.0.push(SideCall {
                purpose: DERIVATION_PURPOSE,
                usage: reply.usage,
                reply: text.clone(),
            });
        }
    }
    let header = HeaderCases {
        cases: cases_of(&text),
        original: deriving.original.clone(),
        prompt: deriving.prompt.clone(),
        again: deriving.again,
    };
    match turns.get_mut(turn) {
        Ok(Some(mut derived)) => {
            derived.0.insert(deriving.rel.clone(), header.clone());
        }
        Ok(None) => {
            commands.entity(turn).try_insert(Derived(BTreeMap::from([(
                deriving.rel.clone(),
                header.clone(),
            )])));
        }
        Err(_) => {}
    }
    commands.entity(deriving.hold).try_despawn();
    if !header.cases.is_empty() {
        run_cases(
            &mut commands,
            deriving.call,
            &tokio,
            &wake,
            &project.0,
            CaseRun {
                rel: deriving.rel.clone(),
                post: deriving.post.clone(),
                header,
                fresh: !deriving.again,
            },
        );
    }
}

/// Review: what the run of the cases found is added to the result of the edit it checked, and the turn
/// notes whether a case does not hold. When the header's cases are fresh from its first derivation, none of
/// them compiled and the header itself does, the edit waits again while the model is asked once more with the compiler's first error, when
/// the episode's budget has room for the call.
fn apply_cases(
    mut calls: Query<
        (Entity, &Answer<CaseReport>, &mut Outcome, &ForAgent),
        (ReadyToSettle, ToolCalls, Without<Applied<Reported>>),
    >,
    agents: Query<&ActiveTurn>,
    mut turns: Query<(Option<&mut Correcting>, Option<&Derived>)>,
    limits: Option<Res<RequestLimits>>,
    mut commands: Commands,
) {
    for (call, answer, mut outcome, &ForAgent(agent)) in &mut calls {
        let turn = agents.get(agent).map(ActiveTurn::turn).ok();
        let report = answer.0.as_ref().ok();
        let again = report.zip(turn).and_then(|(report, turn)| {
            let error = report.uncompiled.as_ref()?;
            let header = turns.get(turn).ok()?.1?.0.get(&report.rel)?;
            let affordable = limits
                .as_ref()
                .is_none_or(|limits| limits.affords_a_tool_call());
            (!header.again && affordable).then(|| {
                (
                    turn,
                    report,
                    header.clone(),
                    retry_prompt(&header.prompt, &header.cases, error),
                )
            })
        });
        if let Some((turn, report, header, prompt)) = again {
            let asked = prompt_request(prompt, limits.as_ref().map(|limits| limits.reply_tokens()));
            let hold = commands.spawn((HoldOf(call), Name::new(HOLD_NAME))).id();
            let deriving = Deriving {
                call,
                hold,
                rel: report.rel.clone(),
                post: report.post.clone(),
                original: header.original,
                prompt: header.prompt,
                again: true,
            };
            commands.entity(call).remove::<Answer<CaseReport>>();
            commands.spawn((
                Name::new(HOLD_NAME),
                deriving,
                ModelRequest::new(asked),
                Effect::default().with_purpose(DERIVATION_PURPOSE),
                ForAgent(agent),
                CallOf(turn),
            ));
            continue;
        }
        commands.entity(call).insert(Applied::<Reported>::new());
        let Some(report) = report else { continue };
        if let Some(note) = &report.note {
            add_to_result(&mut outcome, &[note.as_str()]);
        }
        let Some(turn) = turn else { continue };
        match turns.get_mut(turn) {
            Ok((Some(mut correcting), _)) => correcting.owed = report.failing,
            Ok((None, _)) => {
                commands.entity(turn).try_insert(Correcting {
                    owed: report.failing,
                    asked: 0,
                });
            }
            Err(_) => {}
        }
    }
}

/// Before a turn's model call is sent: the call that follows a report with a case that does not hold asks
/// for no reasoning, for the turn's first `MAX_CORRECTIONS` such calls. A model that cannot switch reasoning
/// off is sent the call without that option.
fn correct_without_reasoning(
    mut requests: Query<(&mut ModelRequest, &CallOf), (Added<Admitted>, With<TurnCall>)>,
    mut turns: Query<&mut Correcting>,
) {
    for (mut call, &CallOf(turn)) in &mut requests {
        let Ok(mut correcting) = turns.get_mut(turn) else {
            continue;
        };
        if !correcting.owed {
            continue;
        }
        correcting.owed = false;
        if correcting.asked == MAX_CORRECTIONS {
            continue;
        }
        correcting.asked += 1;
        let request = call.request_mut();
        request.options.reasoning = Some(Reasoning::Off);
        request.options.on_unsupported = Some(OnUnsupported::Ignore);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(call: &str, expected: &str) -> BoundaryCase {
        BoundaryCase {
            call: call.to_string(),
            expected: expected.to_string(),
        }
    }

    #[test]
    fn the_cases_are_the_case_lines_of_a_reply_without_what_a_model_adds_around_them() {
        let reply = "Here are the cases:\nCase: half(7) => 3\n- Case: `half(-7)` => `-3`;\n2. Case: half(INT_MAX) => INT_MAX / 2\nCase: half(7) => 4\nCase: half(0)\nCase: => 3\nThe function rounds toward zero.\n`Case: half(1) => 0`\nWhy: three halves round toward zero.\nhalf(3) => 1\nCase: [] { Counter c; c.add(2); return c.total(); }() => 2";
        assert_eq!(
            cases_of(reply),
            vec![
                case("half(7)", "3"),
                case("half(-7)", "-3"),
                case("half(INT_MAX)", "INT_MAX / 2"),
                case("half(1)", "0"),
                case("half(3)", "1"),
                case("[] { Counter c; c.add(2); return c.total(); }()", "2")
            ],
            "a call is kept once, a line without both parts is no case, and one without the marker is"
        );
        let many: String = (0..20)
            .map(|index| format!("Case: half({index}) => {}\n", index / 2))
            .collect();
        assert_eq!(cases_of(&many).len(), MAX_CASES);
        assert!(cases_of("The function looks right.").is_empty());
    }

    #[test]
    fn the_derivation_is_asked_from_the_request_and_the_declarations_alone() {
        let prompt = derivation_prompt(
            "  make half round toward zero ",
            Path::new("Source/half.h"),
            "inline int half(int value);\n",
        );
        assert!(
            prompt.contains("\"make half round toward zero\"")
                && prompt.contains("inline int half(int value);")
                && prompt.contains("`Source/half.h`"),
            "{prompt}"
        );
        assert!(
            prompt.contains("Case: <call> => <expected>")
                && prompt.contains("INT_MIN")
                && prompt.contains(
                    "`[] { Counter counter; counter.add(2); return counter.total(); }()`"
                ),
            "{prompt}"
        );
        let request = derivation_request(
            "make half round toward zero",
            Path::new("Source/half.h"),
            "inline int half(int value);",
            Some(512),
        );
        assert_eq!(
            (
                request.chat_history.len(),
                request.tools.len(),
                request.max_tokens,
                request.options.reasoning
            ),
            (1, 0, Some(512), Some(Reasoning::Off))
        );
    }

    #[test]
    fn a_second_derivation_is_asked_with_the_first_reply_and_the_compilers_first_error_only_when_no_case_compiled()
     {
        let unbuilt = |said: &str| CaseResult::NotRun(format!("it did not compile: {said}"));
        let none = [
            unbuilt(
                "codebox_case_0.cpp: In function 'int main()':\ncodebox_case_0.cpp:60:31: error: cannot bind non-const lvalue reference of type 'int&' to an rvalue of type 'int'\n   60 | x",
            ),
            unbuilt("codebox_case_1.cpp:60:9: error: other"),
        ];
        assert_eq!(
            first_error(&none).as_deref(),
            Some(
                "cannot bind non-const lvalue reference of type 'int&' to an rvalue of type 'int'"
            )
        );
        assert_eq!(
            first_error(&[unbuilt("a.cpp:1:1: error: x"), CaseResult::Held]),
            None,
            "one case ran"
        );
        assert_eq!(
            first_error(&[CaseResult::NotRun("no C++ compiler was found".to_string())]),
            None,
            "nothing a second reply can change"
        );
        assert_eq!(first_error(&[]), None);
        let prompt = retry_prompt(
            "the first prompt",
            &[case("parse(\"7\", 0)", "true")],
            "cannot bind",
        );
        assert!(prompt.starts_with("the first prompt\n\n") && prompt.contains("Case: parse(\"7\", 0) => true\nNone of its cases compiled. For the first one the compiler said: cannot bind\n"), "{prompt}");
    }

    #[test]
    fn the_note_lists_only_the_cases_that_do_not_hold_with_what_each_call_returned() {
        let cases = [
            case("half(7)", "3"),
            case("half(-7)", "-3"),
            case("half(INT_MIN)", "INT_MIN / 2"),
            case("half(1, 2)", "0"),
        ];
        let results = [
            CaseResult::Held,
            CaseResult::Differs("-4".to_string()),
            CaseResult::Faulted(
                "half.h:4:5: runtime error:\n  signed integer overflow".to_string(),
            ),
            CaseResult::NotRun("it did not compile".to_string()),
        ];
        let before = [
            CaseResult::Held,
            CaseResult::Held,
            CaseResult::Faulted("overflow".to_string()),
            CaseResult::NotRun("it did not compile".to_string()),
        ];
        let note = cases_note(Path::new("Source/half.h"), &cases, &results, Some(&before)).unwrap();
        assert!(
            note.starts_with(CASES_MARK) && note.contains("1 of 3 cases hold. These 2 do not:"),
            "a case that did not run is not counted: {note}"
        );
        assert!(note.contains("- `half(-7)` returned `-4`. The case expects `-3`. Before this turn's edits the call returned the expected value: an edit of this turn broke it."), "{note}");
        assert!(note.contains("- `half(INT_MIN)` did not return a value. The case expects `INT_MIN / 2`. The run stopped with: half.h:4:5: runtime error: signed integer overflow. Before this turn's edits the call did not return a value either."), "{note}");
        let same = cases_note(
            Path::new("Source/half.h"),
            &cases[1..2],
            &results[1..2],
            Some(&[CaseResult::Differs("-4".to_string())]),
        )
        .unwrap();
        assert!(
            same.contains(
                "The case expects `-3`. Before this turn's edits the call returned the same value."
            ),
            "{same}"
        );
        let alone = cases_note(
            Path::new("Source/half.h"),
            &cases[1..2],
            &results[1..2],
            None,
        )
        .unwrap();
        assert!(
            alone.contains("The case expects `-3`.\nFor each case listed"),
            "a header the turn created has no earlier text to compare with: {alone}"
        );
        assert!(
            !note.contains("half(7)") && !note.contains("half(1, 2)"),
            "{note}"
        );
        assert!(note.contains("When the function does not return that value, the function is wrong for that input: correct it with one more `edit` call on `Source/half.h`.") && note.contains("the case is wrong"), "{note}");

        let held =
            cases_note(Path::new("Source/half.h"), &cases[..1], &results[..1], None).unwrap();
        assert!(held.ends_with("All 1 cases hold."), "{held}");
        assert_eq!(
            cases_note(Path::new("Source/half.h"), &cases[3..], &results[3..], None),
            None,
            "when no case ran there is nothing to report"
        );
    }
}
