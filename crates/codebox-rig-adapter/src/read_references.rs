//! Replace only redundant whole reads in the fitted request, never in the saved conversation.
use rig_core::conversation::{Author, CallRef, Conversation};
use rig_core::message::{Message, ToolResultContent, UserContent};
use rig_core::tool::{FilesRead, content_hash};
use std::collections::HashMap;

#[derive(Default, Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct ReadSavings {
    pub references: usize,
    pub bytes_removed: usize,
}

impl ReadSavings {
    pub(crate) fn add(&mut self, other: Self) {
        self.references += other.references;
        self.bytes_removed += other.bytes_removed;
    }
}

#[derive(bevy_ecs::prelude::Resource)]
pub(crate) struct ReadReferences {
    pub preserve_prefix: bool,
    pub savings: ReadSavings,
}

fn duplicate_positions(
    history: &Conversation,
    preserve_prefix: bool,
) -> HashMap<(usize, usize), String> {
    // A call id can repeat between replies. Resolve it against this reply's facts only.
    let mut previous = HashMap::new();
    let mut replacements = HashMap::new();
    let mut entries = history.entries().peekable();
    while let Some(entry) = entries.next() {
        let Message::Assistant(reply) = entry.message else {
            previous.clear();
            continue;
        };
        let calls: Vec<_> = CallRef::calls(entry.id, reply).collect();
        if calls.is_empty()
            || !calls.iter().all(|(_, call)| {
                call.function.name.as_str() == "read"
                    && call.function.arguments.len() == 1
                    && call
                        .function
                        .arguments
                        .get("path")
                        .is_some_and(|p| p.is_string())
            })
        {
            previous.clear();
            continue;
        }
        let Some(next) = entries.peek() else { break };
        let Message::User { content } = next.message else {
            previous.clear();
            continue;
        };
        let facts = next.facts.of(calls.iter().map(|(at, c)| (*at, &c.id)));
        if content.len() != calls.len() {
            previous.clear();
            continue;
        }
        for (part, ((item, (_, call)), fact)) in content.iter().zip(calls).zip(facts).enumerate() {
            let UserContent::ToolResult(result) = item else {
                previous.clear();
                continue;
            };
            let [ToolResultContent::Text(text)] = result.content.as_slice() else {
                previous.clear();
                continue;
            };
            let Some(FilesRead(files)) = fact.and_then(|ctx| ctx.get::<FilesRead>().ok().flatten())
            else {
                previous.clear();
                continue;
            };
            let [file] = files.as_slice() else {
                previous.clear();
                continue;
            };
            let body = text.text.as_str();
            if result.is_error
                || result.call != call.id
                || result.name.as_str() != "read"
                || !file.lines.is_some_and(|l| l.whole())
                || !(content_hash(body.as_bytes()) == file.hash
                    || body
                        .strip_suffix('\n')
                        .is_some_and(|raw| content_hash(raw.as_bytes()) == file.hash))
            {
                previous.clear();
                continue;
            }
            let path = call.function.arguments["path"].as_str().expect("read path");
            let here = (next.index, part);
            if let Some((older, old_hash, old_body)) =
                previous.insert(file.path.clone(), (here, file.hash.clone(), body))
                && old_hash == file.hash
                && old_body == body
            {
                // Resumed drivers may already have sent the first copy. For fitted API
                // histories keep the newest copy so dropping an old exchange stays safe.
                let (at, direction) = if preserve_prefix {
                    (here, "earlier")
                } else {
                    (older, "later")
                };
                let reference = format!(
                    "[Same full read of {path:?}, sha256 {}. See {direction} full read.]",
                    file.hash.0
                );
                if reference.len() < body.len() {
                    replacements.insert(at, reference);
                }
            }
        }
        entries.next();
    }
    replacements
}

pub(crate) fn replace_duplicates(history: &mut Conversation, preserve_prefix: bool) -> ReadSavings {
    let mut replacements = duplicate_positions(history, preserve_prefix);
    let mut savings = ReadSavings::default();
    if !replacements.is_empty() {
        history.edit_each(Author::plugin("duplicate_reads"), |entry| {
            let Message::User { content } = entry.message else {
                return None;
            };
            let mut edited = None;
            for i in 0..content.len() {
                if let Some(reference) = replacements.remove(&(entry.index, i)) {
                    let content = edited.get_or_insert_with(|| content.clone());
                    let UserContent::ToolResult(result) = content.get_mut(i)? else {
                        return None;
                    };
                    let [ToolResultContent::Text(text)] = result.content.as_mut_slice() else {
                        return None;
                    };
                    savings.references += 1;
                    savings.bytes_removed += text.text.len() - reference.len();
                    text.text = reference;
                }
            }
            edited.map(|content| Message::User { content })
        });
    }
    savings
}

/// Keep only the latest consecutive complete read batches. Recheck on every
/// outgoing view. A workspace action, ambiguous batch or stale file ends reuse.
/// Only the calls and results travel, never the assistant's abandoned text.
pub(crate) fn restart_reads(
    history: &Conversation,
    range: std::ops::Range<usize>,
    project: &std::path::Path,
    dir: &std::path::Path,
    mut remaining: u64,
) -> Vec<rig_core::conversation::Entry> {
    use rig_core::conversation::Entry;
    use rig_core::message::AssistantContent;
    use std::{collections::HashSet, fs, io::Read};
    let Ok(root) = project.canonicalize() else {
        return vec![];
    };
    let mut seen = HashSet::new();
    let mut kept = Vec::new();
    let mut entries = history.entries().take(range.end).skip(range.start).rev();
    'batches: while let Some(next) = entries.next() {
        let Message::User { content } = next.message else {
            break;
        };
        if next.author == Some(&Author::plugin("codebox-continuation")) {
            continue;
        }
        let Some(entry) = entries.next() else { break };
        let Message::Assistant(reply) = entry.message else {
            break;
        };
        let calls: Vec<_> = CallRef::calls(entry.id, reply).collect();
        if calls.is_empty() || content.len() != calls.len() {
            break;
        }
        let facts = next.facts.of(calls.iter().map(|(at, c)| (*at, &c.id)));
        let mut tools = Vec::new();
        for ((item, (_, call)), fact) in content.iter().zip(calls).zip(facts) {
            let UserContent::ToolResult(result) = item else {
                break 'batches;
            };
            let [ToolResultContent::Text(text)] = result.content.as_slice() else {
                break 'batches;
            };
            let Some(FilesRead(files)) = fact.and_then(|ctx| ctx.get::<FilesRead>().ok().flatten())
            else {
                break 'batches;
            };
            let [file] = files.as_slice() else {
                break 'batches;
            };
            let args = &call.function.arguments;
            let Some(name) = args.get("path").and_then(|v| v.as_str()) else {
                break 'batches;
            };
            let Ok(path) = dir.join(name).canonicalize() else {
                break 'batches;
            };
            let body = text.text.as_bytes();
            if call.function.name.as_str() != "read"
                || args.len() != 1
                || result.is_error
                || result.call != call.id
                || result.name.as_str() != "read"
                || !file.lines.is_some_and(|l| l.whole())
                || !path.starts_with(&root)
                || !path.is_file()
                || std::path::Path::new(&file.path) != path
                || !seen.insert(path.clone())
                || body.len() as u64 > remaining
            {
                break 'batches;
            }
            let Ok(input) = fs::File::open(path) else {
                break 'batches;
            };
            let mut current = Vec::new();
            if input
                .take(body.len() as u64 + 1)
                .read_to_end(&mut current)
                .is_err()
                || content_hash(&current) != file.hash
                || (current != body && body.strip_suffix(b"\n") != Some(current.as_slice()))
            {
                break 'batches;
            }
            remaining -= body.len() as u64;
            tools.push(AssistantContent::ToolCall(call.clone()));
        }
        if tools.len() != content.len() {
            break;
        }
        kept.push(Entry::new(next.message.clone()));
        kept.push(Entry::new(Message::from(tools)));
    }
    kept.reverse();
    kept
}
