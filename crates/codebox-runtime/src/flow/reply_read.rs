//! Which of the trees the agent ran this turn read the reply the turn is ending on.
//!
//! A check of a reply is for the person who reads it, so a tree run on a draft vouches for the reply only when
//! the reply is that draft. For each tree the agent ran, its latest run counts, and it read the reply when one of
//! the texts it was given and the reply each carry nearly all of the other's words, in order. A text given as
//! `{"file": path}` was read into the run's state, so a draft file and a draft written inline count alike: a turn
//! that may not write files can still check its reply.
//!
//! The words and the 0.9 bar are CodeBox's `bin/reply-checked`, which answered the same question for Claude Code
//! from its transcript. Two things differ on purpose. `reply-checked` asked only that the draft be in the reply,
//! because it knew which field was the draft file; here any field may be the draft, so the reply must also be in
//! the text, which keeps a short field such as the request from vouching for a long reply. And the in-order count
//! is the longest common subsequence of the words, where `reply-checked` summed `difflib`'s matching blocks.
//!
//! A check that read the reply has not passed it: its verdict is the action it reached, and a check that sent
//! the draft back vouches for nothing. So each tree that read the reply maps to that action (`send`,
//! `fixIdeaDone`, or `Not run: ...` when the run was refused), and the flow says which action passes a reply
//! (a step field's `equals`), as the tree that owns the action is the project's.

use indexmap::IndexMap;
use serde_json::{Map, Value};

const CONTAINED: f64 = 0.9;

/// The trees whose latest run by the agent read the reply, each mapped to the action that run reached.
pub fn trees_that_read(tree_runs: &[Value], reply: &str) -> Map<String, Value> {
    let mut latest: IndexMap<&str, &Value> = IndexMap::new();
    for run in tree_runs
        .iter()
        .filter(|run| run.get("via").and_then(Value::as_str) == Some("tool"))
    {
        if let Some(tree_id) = run.get("treeId").and_then(Value::as_str) {
            latest.insert(tree_id, run);
        }
    }
    let said = words(reply);
    let mut read = Map::new();
    for (tree_id, run) in latest {
        let texts = run
            .get("state")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|state| state.values())
            .filter_map(Value::as_str);
        let outcome = run
            .get("outcome")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let reached = outcome.strip_prefix("Final Action: ").unwrap_or(outcome);
        if texts.map(words).any(|text| share(&text, &said)) {
            read.insert(tree_id.to_string(), Value::String(reached.to_string()));
        }
    }
    read
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn share(text: &[String], reply: &[String]) -> bool {
    if text.is_empty() || reply.is_empty() {
        return false;
    }
    let mut previous = vec![0usize; reply.len() + 1];
    let mut current = vec![0usize; reply.len() + 1];
    for wanted in text {
        for (index, word) in reply.iter().enumerate() {
            current[index + 1] = if wanted == word {
                previous[index] + 1
            } else {
                previous[index + 1].max(current[index])
            };
        }
        std::mem::swap(&mut previous, &mut current);
    }
    let common = previous[reply.len()] as f64;
    common / text.len() as f64 >= CONTAINED && common / reply.len() as f64 >= CONTAINED
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const DRAFT: &str = "Yes, a script note with velocity 0 plays at 63. The override passes the test at line 224, \
        then the fallback at line 228 replaces the 0 with 63, and sendNoteOn sends it.";

    fn run(tree_id: &str, answer: &str) -> Value {
        json!({"treeId": tree_id, "via": "tool", "outcome": "Final Action: send", "state": {"answer": answer, "request": "is a velocity 0 note silent"}})
    }

    #[test]
    fn a_tree_read_the_reply_when_its_latest_run_was_given_that_text() {
        let reply = format!("{DRAFT}\n\nDone.");
        assert_eq!(
            trees_that_read(&[run("answer_check", DRAFT)], &reply).get("answer_check"),
            Some(&json!("send"))
        );

        let rewritten = "No, it is silent: the note never sounds because the scheduler drops it before sending.";
        assert!(
            trees_that_read(&[run("answer_check", DRAFT)], rewritten).is_empty(),
            "a different reply was not read"
        );

        let earlier = run(
            "answer_check",
            "An earlier draft about something else entirely, with other words.",
        );
        assert!(
            trees_that_read(&[run("answer_check", DRAFT), earlier], DRAFT).is_empty(),
            "only the latest run counts"
        );
    }

    #[test]
    fn a_check_that_read_the_reply_gives_the_action_it_reached() {
        let mut sent_back = run("answer_check", DRAFT);
        sent_back["outcome"] = json!("Final Action: fixIdeaDone");
        assert_eq!(
            trees_that_read(&[sent_back], DRAFT).get("answer_check"),
            Some(&json!("fixIdeaDone"))
        );

        let mut refused = run("answer_check", DRAFT);
        refused["outcome"] = json!("Not run: state incomplete");
        assert_eq!(
            trees_that_read(&[refused], DRAFT).get("answer_check"),
            Some(&json!("Not run: state incomplete"))
        );
    }

    #[test]
    fn a_short_field_or_a_run_by_the_flow_does_not_vouch_for_the_reply() {
        let reply = format!("Is a velocity 0 note silent? {DRAFT}");
        assert!(
            trees_that_read(
                &[run("answer_check", "a draft the reply does not carry")],
                &reply
            )
            .is_empty(),
            "the request alone is not the reply"
        );
        let half = format!(
            "{DRAFT} {}",
            "and a second half the check never read, ".repeat(6)
        );
        assert!(
            trees_that_read(&[run("answer_check", DRAFT)], &half).is_empty(),
            "a reply that grew past its draft was not read"
        );
        let by_flow = json!({"treeId": "answer_check", "via": "hook", "state": {"answer": DRAFT}});
        assert!(
            trees_that_read(&[by_flow], DRAFT).is_empty(),
            "a run by the flow is not the agent's check"
        );
    }
}
