//! A repository's own instructions on Rig's kernel. The subscription command lines start their model with the
//! repository's instruction loader switched off, so without this an agent enters a repository with none of its
//! rules. `DirectivesPlugin` reads the files a repository writes for agents (`ProjectDirectives`: `CLAUDE.md`,
//! `.claude/CLAUDE.md`, `AGENTS.md` and the rule files its `refactor.toml` names) from the directory the agent
//! works in and gives them to the model as a section of the agent's system prompt, where Rig keeps a project's
//! instructions. The section is written when the agent is made and again when the agent moves, so it always
//! holds the files of the repository the agent is in; an agent in a directory with none has no section.

use std::path::Path;

use rig_ecs::prelude::*;
use rig_harness::services::{ProjectRoot, WorkDir};

use crate::directives::ProjectDirectives;

/// The tag of the system prompt section that holds the repository's instructions.
pub const PROJECT_DIRECTIVES: &str = "project_directives";

/// Gives every agent the instructions of the repository it works in.
pub struct DirectivesPlugin;

impl Plugin for DirectivesPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_agent).add_observer(on_moved);
    }
}

/// The prompt sections, each with the agent it is of.
type Sections<'w, 's> = Query<'w, 's, (Entity, &'static mut PromptSection, &'static SectionOf)>;

/// An agent as it is made is given the instructions of the project's directory.
fn on_agent(
    made: On<Add<Agent>>,
    root: Res<ProjectRoot>,
    mut sections: Sections,
    mut commands: Commands,
) {
    write(made.entity, &root.0, &mut sections, &mut commands);
}

/// An agent that moved is given the instructions of the directory it moved to.
fn on_moved(
    moved: On<Insert<WorkDir>>,
    dirs: Query<&WorkDir, With<Agent>>,
    mut sections: Sections,
    mut commands: Commands,
) {
    if let Ok(WorkDir(dir)) = dirs.get(moved.entity) {
        write(moved.entity, dir, &mut sections, &mut commands);
    }
}

/// Makes `agent`'s section hold the instructions found from `dir`: written, rewritten or taken away.
fn write(agent: Entity, dir: &Path, sections: &mut Sections, commands: &mut Commands) {
    let directives = ProjectDirectives::discover(dir);
    let own = sections
        .iter_mut()
        .find(|(_, section, of)| of.0 == agent && section.tag == PROJECT_DIRECTIVES);
    match (own, directives.is_empty()) {
        (Some((section, _, _)), true) => commands.entity(section).despawn(),
        (Some((_, mut section, _)), false) => {
            let text = directives.section();
            if section.text != text {
                section.text = text;
            }
        }
        (None, false) => {
            commands.spawn((
                PromptSection::new(
                    PromptSection::ORDER_PROJECT,
                    PROJECT_DIRECTIVES,
                    directives.section(),
                ),
                SectionOf(agent),
            ));
        }
        (None, true) => {}
    }
}
