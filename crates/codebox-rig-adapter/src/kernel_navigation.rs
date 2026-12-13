//! Keep Rig's traversal, workspace placement, permissions and explicit queries.
use rig_core::completion::ToolAnnotations;
use rig_core::tool::{
    KeptEnd, OutputCut, Tool, ToolContext, ToolExecutionError, ToolOutput, Touches,
};
use rig_ecs::prelude::*;
use rig_harness::per_call::{AppPerCallExt, CallPlace, PerCallTool};
use rig_tools::{FilesListed, List, ListArgs};
use serde_json::Value;

pub(crate) struct NavigationPlugin;

impl Plugin for NavigationPlugin {
    fn build(&self, app: &mut App) {
        app.add_tool_per_call(Overview::default(), ToolOptions::default())
            .add_observer(|start: On<Add<TurnOf>>, mut commands: Commands| {
                commands
                    .entity(start.entity)
                    .try_insert(Previous::default());
            })
            .add_systems(AgentPass, compact_repeat.in_set(ReviewSystems::Edit));
    }
}

#[derive(Clone, Default)]
struct Overview(List);

impl PerCallTool for Overview {
    fn at(&self, place: CallPlace) -> Self {
        Self(self.0.at(place))
    }
}

fn priority(path: &str) -> u8 {
    let name = path.to_ascii_lowercase();
    match name.as_str() {
        "src/" | "source/" | "include/" | "lib/" | "app/" | "sources/" => 0,
        "cmakelists.txt" | "makefile" | "meson.build" | "tests/" | "test/" => 1,
        "vendor/" | "third_party/" | "external/" | "build/" | "node_modules/" => 5,
        _ if matches!(
            name.rsplit('.').next(),
            Some("cpp" | "cc" | "cxx" | "h" | "hpp" | "c" | "hxx" | "inl" | "rs")
        ) =>
        {
            2
        }
        _ if path.ends_with('/') => 3,
        _ => 4,
    }
}

impl Tool for Overview {
    const NAME: &'static str = List::NAME;
    type Args = ListArgs;
    type Output = String;
    type Error = ToolExecutionError;
    fn description(&self) -> String {
        "List a directory. Default shows one level, source first, up to 64 entries or 2 KiB. Narrow with path or use glob for recursive matches. Respects git ignores.".into()
    }
    fn parameters(&self) -> Value {
        let mut schema = self.0.parameters();
        schema["properties"]["depth"]["description"] =
            "Levels to list. Defaults to 1, or recursive with glob.".into();
        schema
    }
    fn footprint(&self, args: &ListArgs) -> Touches {
        self.0.footprint(args)
    }
    fn annotations(&self) -> ToolAnnotations {
        self.0.annotations()
    }
    async fn call(
        &self,
        cx: &mut ToolContext,
        mut args: ListArgs,
    ) -> Result<String, ToolExecutionError> {
        if args.depth.is_some() || args.glob.is_some() {
            return self.0.call(cx, args).await;
        }
        args.depth = Some(1);
        let original = self.0.call(cx, args).await?;
        let Some(mut listing) = cx.result::<FilesListed>()? else {
            return Ok(original);
        };
        let consumed: usize = listing.entries.iter().map(|s| s.len() + 1).sum();
        let rest = &original[consumed..];
        let total = cx
            .result::<OutputCut>()?
            .map_or(listing.entries.len(), |cut| cut.total_lines);
        listing.entries.sort_by_cached_key(|s| priority(s));
        let mut text = String::new();
        let mut count = 0;
        for line in listing.entries.iter().take(64) {
            if text.len() + line.len() + 1 > 2048 {
                break;
            }
            text.push_str(line);
            text.push('\n');
            count += 1;
        }
        if count < listing.entries.len() {
            text.push_str(&format!(
                "[{} additional entries omitted. Narrow by path or glob.]\n",
                listing.entries.len() - count
            ));
            listing.entries.truncate(count);
            cx.insert_result(OutputCut {
                kept: KeptEnd::Start,
                kept_lines: count,
                total_lines: total,
                spill: None,
            })?;
        }
        // Preserve Rig's traversal errors and notices for any upstream truncation.
        text.push_str(rest);
        cx.insert_result(listing)?;
        Ok(text)
    }
}

#[derive(Component, Default)]
struct Previous(Option<(String, Value, String)>);
#[derive(Component)]
struct Reviewed;

// Always run the tool, comparing only what this turn actually saw.
#[allow(clippy::type_complexity)]
fn compact_repeat(
    mut calls: Query<
        (Entity, &ToolRequest, &Published, &mut Outcome, &ForAgent),
        (ReadyToSettle, ToolCalls, Without<Reviewed>),
    >,
    agents: Query<&ActiveTurn>,
    mut turns: Query<&mut Previous>,
    mut commands: Commands,
) {
    for (id, request, published, mut outcome, &ForAgent(agent)) in &mut calls {
        commands.entity(id).insert(Reviewed);
        let Ok(Some(list)) = published.0.get::<FilesListed>() else {
            continue;
        };
        let Ok(active) = agents.get(agent) else {
            continue;
        };
        let Ok(mut previous) = turns.get_mut(active.turn()) else {
            continue;
        };
        let (text, failed) = crate::kernel_hold::said(&outcome);
        if failed {
            continue;
        }
        let key = (
            list.root,
            Value::Object(request.call.function.arguments.clone()),
            text,
        );
        let hint = "Same listing. Narrow path or glob.";
        if previous.0.as_ref() == Some(&key) && key.2.len() > hint.len() {
            *outcome = outcome
                .tool_result()
                .with_output(ToolOutput::text(hint))
                .into();
        }
        previous.0 = Some(key);
    }
}
