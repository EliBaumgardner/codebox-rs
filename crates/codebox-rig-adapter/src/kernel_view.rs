//! The terminal front on Rig's own view. One kernel app lives for the whole session and the person types into
//! Rig's terminal view in the same process: its transcript, input, key bindings, pickers and status line are
//! Rig's (`rig_tui::TuiPlugins`), with Rig's `/help` and `/quit`. The harness is the one every other run
//! composes (`add_harness`), with the policy of each turn decided as its prompt arrives (`PolicyPlugin`) and the
//! suite's trace written as the agent works. The status line says the mode, the backend and the directory of
//! the turn's policy, which is codebox's own to show. What the project's flow reports for the person reaches the
//! screen as the kernel's notices, which the flow plugin sends. `add_terminal_view` adds all of it to an app, so a test
//! drives the same composition through Rig's test screen; `run_view` runs it on the terminal.

use std::path::PathBuf;

use anyhow::Result;
use rig_basics::BasicCommandsPlugin;
use rig_ecs::prelude::*;
use rig_harness::ask::AskPlugin;
use rig_harness::clock::ClockPlugin;
use rig_harness::commands::CommandPlugin;
use rig_harness::host::exit::ExitPlugin;
use rig_harness::host::launcher::Invoked;
use rig_harness::pick::PickPlugin;
use rig_harness::run::RunPlugin;
use rig_harness::services::{ProjectRoot, WorkDir};
use rig_harness::{HeadlessPlugins, PluginGroup};
use rig_tui::{Side, StatusItem, StatusItems, StatusSystems, Tone, TuiPlugins};
use tokio::runtime::Handle;

use codebox_runtime::PermissionMode;

use crate::kernel_guardrails::TurnPolicy;
use crate::kernel_policy::PolicyPlugin;
use crate::kernel_run::{KernelRun, TraceReport, add_harness, add_trace};

/// The name of the status line item that says the turn's policy.
pub const POLICY_ITEM: &str = "policy";

/// Where the policy item sits on the left of the status line: after Rig's `model` (30) and `reasoning` (40).
const POLICY_ORDER: u8 = 45;

/// How long the policy item stays as the line narrows: among the last to go.
const POLICY_KEEP: u8 = 18;

/// Adds the harness and Rig's terminal view to `app`. The trace of the session is appended to `trace_out`, and
/// what it adds up is returned.
pub fn add_terminal_view(
    app: &mut App,
    run: KernelRun,
    session_id: &str,
    trace_out: Option<PathBuf>,
    tokio: Handle,
) -> Result<TraceReport> {
    let config = run.config.clone();
    app.add_plugins((CommandPlugin, AskPlugin, PickPlugin));
    add_harness(app, run, tokio);
    if config.turn_profile_override.deduplicate_reads {
        app.add_systems(PostUpdate, show_read_savings.in_set(StatusSystems::Show));
    }
    let report = add_trace(app, trace_out, session_id, config.clone())?;
    app.add_plugins((PolicyPlugin::new(config), TuiPlugins, BasicCommandsPlugin))
        .add_systems(PostUpdate, show_policy.in_set(StatusSystems::Show));
    Ok(report)
}

/// Runs the session on the terminal until the person quits, and returns what its trace added up.
pub fn run_view(
    run: KernelRun,
    session_id: &str,
    trace_out: Option<PathBuf>,
    tokio: Handle,
) -> Result<TraceReport> {
    let mut app = App::new();
    // The binary sets up its own log before a run, so Bevy's is left out.
    app.add_plugins(HeadlessPlugins.build().disable::<bevy_log::LogPlugin>())
        .add_plugins((ExitPlugin, ClockPlugin, RunPlugin))
        .insert_resource(Invoked {
            terminal: true,
            ..Invoked::default()
        });
    let report = add_terminal_view(&mut app, run, session_id, trace_out, tokio)?;
    app.run();
    Ok(report)
}

/// What the status line says of a policy in a directory.
pub fn policy_text(mode: PermissionMode, backend: &str, dir: &std::path::Path) -> String {
    let place = dir.file_name().map_or_else(
        || dir.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    format!("{} · {backend} · {place}", mode.as_str())
}

/// The agents whose policy or directory changed.
type Shown<'w, 's> = Query<
    'w,
    's,
    (
        &'static TurnPolicy,
        Option<&'static WorkDir>,
        &'static mut StatusItems,
    ),
    (
        With<Agent>,
        Or<(Changed<TurnPolicy>, Changed<WorkDir>, Added<StatusItems>)>,
    ),
>;

/// Shows the mode, the backend and the directory of each agent's policy on its status line.
fn show_policy(mut agents: Shown, root: Res<ProjectRoot>) {
    for (TurnPolicy(policy), dir, mut items) in &mut agents {
        let dir = dir.map_or(root.0.as_path(), |dir| dir.0.as_path());
        let text = policy_text(policy.permission_mode, &policy.profile.active_backend, dir);
        let tone = match policy.permission_mode {
            PermissionMode::ReadOnly => Tone::Dim,
            _ => Tone::Bold,
        };
        items.show(
            StatusItem::new(POLICY_ITEM, Side::Left, POLICY_ORDER, POLICY_KEEP).says(text, tone),
        );
    }
}

fn show_read_savings(
    stats: Res<crate::read_references::ReadReferences>,
    mut items: Query<&mut StatusItems, With<Agent>>,
) {
    let saved = stats.savings;
    for mut item in &mut items {
        let text = format!(
            "read_refs={} bytes_removed={}",
            saved.references, saved.bytes_removed
        );
        item.show(
            StatusItem::new("read_refs", Side::Left, POLICY_ORDER + 1, POLICY_KEEP)
                .says(text, Tone::Dim),
        );
    }
}
