//! Declaration layout: spots the groups inside a run of same-type declarations and opens the
//! blank lines between them, with no model call.
//!
//! Three parts, each usable alone:
//! - [`declaration_runs`] reads a C++ source with `tree-sitter-cpp` and returns every run of
//!   adjacent one-line declarations of one type family, with the blank lines already in it.
//! - [`GroupModel`] scores each neighbouring pair of a run (a LightGBM model read by `bosk`,
//!   trained on the features [`pair_features`] computes) and gives a [`Verdict`]: a blank line
//!   belongs there, it does not, or the model is not sure. The two floors that separate the
//!   three are measured on held-out code and stored beside the model.
//! - [`open_groups`] inserts the blank lines and pads each new group to its own columns.
//!
//! The features are computed here and nowhere else: `codebox-layout pairs` writes them for the
//! trainer (`eval-train/layout/train_declaration_groups.py`), so what the model is trained on is
//! what it is given at run time.

use crate::native_cxx::new_cpp_parser;
use crate::{BackendError, Result};
use bosk::{LgbModel, Model};
use regex::Regex;
use serde::Deserialize;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;
use tree_sitter::Node;

const BUNDLED_MODEL: &str = include_str!("../models/declaration_groups.lgb");
const BUNDLED_FLOORS: &str = include_str!("../models/declaration_groups.json");

static CALLED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([A-Za-z_][\w:]*)\s*\(").expect("call pattern"));
static IDENTIFIER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z_]\w*").expect("identifier pattern"));
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d[\w.]*").expect("number pattern"));
static LITERAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:[-+]?[\d.]+[fFuUlL]*|true|false|nullptr)$").expect("literal pattern")
});
static TRAILING_MARK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\d+|[A-Z])$").expect("stem pattern"));

const STORAGE_WORDS: [&str; 3] = ["static", "constexpr", "thread_local"];
const DROPPED_WORDS: [&str; 2] = ["inline", "mutable"];
const LONGEST_RUN_COUNTED: usize = 12;

/// One declaration that stands alone on its line.
#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    /// 1-based line.
    pub line: usize,
    /// Byte column the declaration starts at.
    pub column: usize,
    /// Byte columns of the declared name within its line.
    pub name_start: usize,
    pub name_end: usize,
    pub family: String,
    pub name: String,
    pub initializer: String,
}

/// Adjacent declarations of one type family, at one indentation, with at most a single blank
/// line between neighbours. `cut_before[i]` says a blank line already stands above
/// `declarations[i]`; it is false for the first.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub declarations: Vec<Declaration>,
    pub cut_before: Vec<bool>,
}

/// What the model says about one neighbouring pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// A blank line belongs above the second declaration.
    Cut,
    /// The two belong to one group.
    Keep,
    /// The score lies between the two floors: left for a reader.
    Unsure,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    /// 1-based line of the pair's second declaration.
    pub line: usize,
    pub score: f64,
    pub verdict: Verdict,
    /// Whether a blank line already stands there.
    pub already_cut: bool,
}

#[derive(Deserialize)]
struct Floors {
    cut_floor: f64,
    keep_ceiling: f64,
    min_run: usize,
}

/// The pair scorer and the two measured floors that turn a score into a verdict.
pub struct GroupModel {
    booster: LgbModel,
    pub cut_floor: f64,
    pub keep_ceiling: f64,
    /// Runs with fewer declarations than this are left as they are.
    pub min_run: usize,
}

impl GroupModel {
    pub fn parse(model_text: &str, floors_json: &str) -> Result<Self> {
        let booster = LgbModel::parse(model_text)
            .map_err(|e| BackendError::Parse(format!("declaration-group model: {e}")))?;
        let floors: Floors = serde_json::from_str(floors_json)
            .map_err(|e| BackendError::Parse(format!("declaration-group floors: {e}")))?;
        Ok(Self {
            booster,
            cut_floor: floors.cut_floor,
            keep_ceiling: floors.keep_ceiling,
            min_run: floors.min_run,
        })
    }

    /// The model shipped in this crate.
    pub fn bundled() -> Result<Self> {
        Self::parse(BUNDLED_MODEL, BUNDLED_FLOORS)
    }

    pub fn score(&self, features: &[f64]) -> Result<f64> {
        self.booster
            .predict(features)
            .map_err(|e| BackendError::Parse(format!("declaration-group model: {e}")))
    }

    pub fn verdict(&self, score: f64) -> Verdict {
        if score >= self.cut_floor {
            return Verdict::Cut;
        }
        if score <= self.keep_ceiling {
            return Verdict::Keep;
        }
        Verdict::Unsure
    }

    /// One decision per neighbouring pair of the run; none for a run shorter than `min_run`.
    pub fn decide(&self, run: &Run) -> Result<Vec<Decision>> {
        if run.declarations.len() < self.min_run {
            return Ok(Vec::new());
        }
        let traits = run_traits(run);
        let mut decisions = Vec::with_capacity(run.declarations.len().saturating_sub(1));
        for index in 0..run.declarations.len().saturating_sub(1) {
            let score = self.score(&features_at(run, &traits, index))?;
            decisions.push(Decision {
                line: run.declarations[index + 1].line,
                score,
                verdict: self.verdict(score),
                already_cut: run.cut_before[index + 1],
            });
        }
        Ok(decisions)
    }
}

/// Every run of two or more declarations in the source.
pub fn declaration_runs(source: &str) -> Result<Vec<Run>> {
    let mut parser = new_cpp_parser()?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| BackendError::Parse("tree-sitter-cpp returned None".into()))?;
    let lines: Vec<&str> = source.split('\n').collect();
    let mut runs = Vec::new();
    collect_runs(tree.root_node(), source, &lines, &mut runs);
    runs.sort_by_key(|run| run.declarations[0].line);
    Ok(runs)
}

fn collect_runs(node: Node<'_>, source: &str, lines: &[&str], runs: &mut Vec<Run>) {
    let mut current: Option<Run> = None;
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        let declaration = read_declaration(child, source, lines);
        let joined = match (&mut current, &declaration) {
            (Some(run), Some(next)) => join(run, next, lines),
            _ => false,
        };
        if !joined {
            close(current.take(), runs);
            if let Some(first) = declaration {
                current = Some(Run {
                    declarations: vec![first],
                    cut_before: vec![false],
                });
            }
        }
        collect_runs(child, source, lines, runs);
    }
    close(current, runs);
}

fn join(run: &mut Run, next: &Declaration, lines: &[&str]) -> bool {
    let previous = &run.declarations[run.declarations.len() - 1];
    if previous.family != next.family || previous.column != next.column {
        return false;
    }
    let gap = next.line - previous.line;
    let blank_between = gap == 2 && lines[next.line - 2].trim().is_empty();
    if gap != 1 && !blank_between {
        return false;
    }
    run.declarations.push(next.clone());
    run.cut_before.push(blank_between);
    true
}

fn close(run: Option<Run>, runs: &mut Vec<Run>) {
    if let Some(run) = run
        && run.declarations.len() > 1
    {
        runs.push(run);
    }
}

fn read_declaration(node: Node<'_>, source: &str, lines: &[&str]) -> Option<Declaration> {
    if !matches!(node.kind(), "declaration" | "field_declaration") {
        return None;
    }
    let row = node.start_position().row;
    if row != node.end_position().row {
        return None;
    }
    let line = lines.get(row)?;
    let text = node.utf8_text(source.as_bytes()).ok()?;
    if line.trim() != text.trim() || !text.trim_end().ends_with(';') {
        return None;
    }
    let mut cursor = node.walk();
    let mut declarators = node.children_by_field_name("declarator", &mut cursor);
    let declarator = declarators.next()?;
    if declarators.next().is_some() {
        return None;
    }
    let name_node = declared_name(declarator)?;
    let column = node.start_position().column;
    let name_start = name_node.start_position().column;
    let name_end = name_node.end_position().column;
    let family = type_family(line.get(column..name_start)?);
    if family.is_empty() {
        return None;
    }
    Some(Declaration {
        line: row + 1,
        column,
        name_start,
        name_end,
        family,
        name: line.get(name_start..name_end)?.to_string(),
        initializer: initializer_text(line.get(name_end..)?),
    })
}

fn declared_name(declarator: Node<'_>) -> Option<Node<'_>> {
    let mut node = declarator;
    loop {
        match node.kind() {
            "identifier" | "field_identifier" => return Some(node),
            "init_declarator"
            | "pointer_declarator"
            | "reference_declarator"
            | "array_declarator" => {
                node = node.child_by_field_name("declarator").or_else(|| {
                    let mut cursor = node.walk();
                    node.named_children(&mut cursor).find(|child| {
                        child.kind().ends_with("declarator") || child.kind().ends_with("identifier")
                    })
                })?;
            }
            _ => return None,
        }
    }
}

/// The type family a declaration belongs to, from the text before its name: every reference,
/// every pointer, one template whatever its arguments, or one plain type as spelled, with
/// `static`, `constexpr`, `thread_local` and a `const` outside template arguments each making a
/// family of their own.
pub fn type_family(prefix: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut depth = 0usize;
    for c in prefix.chars() {
        if c == '<' {
            depth += 1;
        }
        if c == '>' {
            depth = depth.saturating_sub(1);
        }
        if c.is_whitespace() && depth == 0 {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            continue;
        }
        word.push(c);
    }
    if !word.is_empty() {
        words.push(word);
    }
    let mut storage: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .filter(|word| STORAGE_WORDS.contains(word))
        .collect();
    if words.iter().any(|word| word == "const") {
        storage.push("const");
    }
    let base: String = words
        .iter()
        .filter(|word| {
            let word = word.as_str();
            !STORAGE_WORDS.contains(&word) && !DROPPED_WORDS.contains(&word) && word != "const"
        })
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    let mut base: String = base.split_whitespace().collect::<Vec<_>>().join(" ");
    for mark in ["*", "&", "<", ">", ",", ":"] {
        base = base
            .replace(&format!(" {mark}"), mark)
            .replace(&format!("{mark} "), mark);
    }
    if base.is_empty() {
        return String::new();
    }
    if base.ends_with('&') {
        base = "reference".to_string();
    } else if base.ends_with('*') {
        base = "pointer".to_string();
    } else if let Some(open) = base.find('<') {
        base = format!("{}<>", &base[..open]);
    }
    storage.push(&base);
    storage.join(" ")
}

fn initializer_text(after_name: &str) -> String {
    let rest = after_name.trim().trim_end_matches(';').trim();
    let rest = rest.strip_prefix('=').unwrap_or(rest).trim();
    rest.to_string()
}

struct Traits {
    words: Vec<String>,
    calls: BTreeSet<String>,
    kind: u8,
    shape: String,
    operands: BTreeSet<String>,
    stem: String,
    depth: i32,
}

/// The words a name is made of, lowercased: `seedWidth` is `seed`, `width`.
pub fn name_words(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut words = Vec::new();
    let mut current = String::new();
    for (index, &c) in chars.iter().enumerate() {
        if !c.is_ascii_alphanumeric() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current).to_lowercase());
            }
            continue;
        }
        let boundary = current.chars().last().is_some_and(|previous| {
            let next_is_lower = chars.get(index + 1).is_some_and(|n| n.is_ascii_lowercase());
            previous.is_ascii_digit() != c.is_ascii_digit()
                || (previous.is_ascii_lowercase() && c.is_ascii_uppercase())
                || (previous.is_ascii_uppercase() && c.is_ascii_uppercase() && next_is_lower)
        });
        if boundary {
            words.push(std::mem::take(&mut current).to_lowercase());
        }
        current.push(c);
    }
    if !current.is_empty() {
        words.push(current.to_lowercase());
    }
    words
}

fn run_traits(run: &Run) -> Vec<Traits> {
    let mut depth_of: HashMap<&str, i32> = HashMap::new();
    let mut traits = Vec::with_capacity(run.declarations.len());
    for declaration in &run.declarations {
        let text = declaration.initializer.as_str();
        let operands: BTreeSet<String> = IDENTIFIER
            .find_iter(text)
            .map(|m| m.as_str().to_string())
            .collect();
        let calls: BTreeSet<String> = CALLED
            .captures_iter(text)
            .map(|c| c[1].to_string())
            .collect();
        let kind = if text.is_empty() {
            0
        } else if !calls.is_empty() {
            3
        } else if LITERAL.is_match(text) {
            1
        } else {
            2
        };
        let shape = NUMBER
            .replace_all(&IDENTIFIER.replace_all(text, "I"), "N")
            .replace(' ', "");
        let depth = 1 + operands
            .iter()
            .filter_map(|operand| depth_of.get(operand.as_str()).copied())
            .max()
            .unwrap_or(-1);
        depth_of.insert(declaration.name.as_str(), depth);
        traits.push(Traits {
            words: name_words(&declaration.name),
            calls,
            kind,
            shape,
            operands,
            stem: TRAILING_MARK.replace(&declaration.name, "").to_lowercase(),
            depth,
        });
    }
    traits
}

fn jaccard<T: Ord>(a: &BTreeSet<T>, b: &BTreeSet<T>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let shared = a.intersection(b).count();
    shared as f64 / (a.len() + b.len() - shared) as f64
}

fn word_set(traits: &Traits) -> BTreeSet<&str> {
    traits.words.iter().map(String::as_str).collect()
}

fn common_prefix<'a>(
    a: impl Iterator<Item = &'a String>,
    b: impl Iterator<Item = &'a String>,
) -> f64 {
    a.zip(b).take_while(|(x, y)| x == y).count() as f64
}

/// How alike two names are spelled: the share of two-letter pieces they have in common.
fn alike(a: &str, b: &str) -> f64 {
    let pieces = |name: &str| -> Vec<(char, char)> {
        let chars: Vec<char> = name.chars().collect();
        chars.windows(2).map(|pair| (pair[0], pair[1])).collect()
    };
    let (left, mut right) = (pieces(a), pieces(b));
    if left.is_empty() || right.is_empty() {
        return f64::from(u8::from(a == b));
    }
    let total = (left.len() + right.len()) as f64;
    let mut shared = 0.0;
    for piece in left {
        if let Some(position) = right.iter().position(|other| *other == piece) {
            right.swap_remove(position);
            shared += 1.0;
        }
    }
    2.0 * shared / total
}

fn flag(value: bool) -> f64 {
    f64::from(u8::from(value))
}

/// The names of [`pair_features`]' values, in order.
pub const FEATURE_NAMES: [&str; 45] = [
    "words_here",
    "words_shared",
    "words_prefix",
    "words_suffix",
    "words_left",
    "words_right",
    "words_dip",
    "calls_here",
    "calls_left",
    "calls_right",
    "calls_dip",
    "kind_same",
    "kind_same_left",
    "kind_same_right",
    "kind_first",
    "kind_second",
    "word_count_first",
    "word_count_second",
    "has_left",
    "has_right",
    "run_length",
    "before",
    "after",
    "shape_here",
    "shape_left",
    "shape_right",
    "shape_dip",
    "operands_here",
    "operands_left",
    "operands_right",
    "operands_dip",
    "stem_here",
    "stem_left",
    "stem_right",
    "alike_here",
    "alike_left",
    "alike_right",
    "alike_dip",
    "reads_first",
    "reads_earlier",
    "depth_first",
    "depth_second",
    "depth_step",
    "depth_same_right",
    "depth_same_left",
];

/// What the model is given for the pair `declarations[index]`, `declarations[index + 1]`: how
/// the two names, initializer calls and initializer patterns compare with each other and with
/// the neighbours on each side, and which value is worked out from which.
pub fn pair_features(run: &Run, index: usize) -> Vec<f64> {
    features_at(run, &run_traits(run), index)
}

fn features_at(run: &Run, traits: &[Traits], index: usize) -> Vec<f64> {
    let count = traits.len();
    let (first, second) = (&traits[index], &traits[index + 1]);
    let left = index.checked_sub(1).map(|i| &traits[i]);
    let right = traits.get(index + 2);
    let names = |i: usize| run.declarations[i].name.as_str();

    let words = |x: &Traits, y: &Traits| jaccard(&word_set(x), &word_set(y));
    let calls = |x: &Traits, y: &Traits| jaccard(&x.calls, &y.calls);
    let shape = |x: &Traits, y: &Traits| flag(!x.shape.is_empty() && x.shape == y.shape);
    let operands = |x: &Traits, y: &Traits| jaccard(&x.operands, &y.operands);
    let stem = |x: &Traits, y: &Traits| flag(x.stem == y.stem);
    let sides = |measure: &dyn Fn(&Traits, &Traits) -> f64| {
        let here = measure(first, second);
        let before = left.map_or(0.0, |l| measure(l, first));
        let after = right.map_or(0.0, |r| measure(second, r));
        (here, before, after)
    };

    let (words_here, words_left, words_right) = sides(&words);
    let (calls_here, calls_left, calls_right) = sides(&calls);
    let (shape_here, shape_left, shape_right) = sides(&shape);
    let (operands_here, operands_left, operands_right) = sides(&operands);
    let (stem_here, stem_left, stem_right) = sides(&stem);
    let alike_here = alike(names(index), names(index + 1));
    let alike_left = if index > 0 {
        alike(names(index - 1), names(index))
    } else {
        0.0
    };
    let alike_right = if index + 2 < count {
        alike(names(index + 1), names(index + 2))
    } else {
        0.0
    };
    let reads_earlier = (0..=index).any(|i| second.operands.contains(names(i)));

    vec![
        words_here,
        word_set(first).intersection(&word_set(second)).count() as f64,
        common_prefix(first.words.iter(), second.words.iter()),
        common_prefix(first.words.iter().rev(), second.words.iter().rev()),
        words_left,
        words_right,
        words_left.max(words_right) - words_here,
        calls_here,
        calls_left,
        calls_right,
        calls_left.max(calls_right) - calls_here,
        flag(first.kind == second.kind),
        flag(left.is_some_and(|l| l.kind == first.kind)),
        flag(right.is_some_and(|r| r.kind == second.kind)),
        f64::from(first.kind),
        f64::from(second.kind),
        first.words.len() as f64,
        second.words.len() as f64,
        flag(left.is_some()),
        flag(right.is_some()),
        count.min(LONGEST_RUN_COUNTED) as f64,
        index as f64,
        (count - 2 - index) as f64,
        shape_here,
        shape_left,
        shape_right,
        shape_left.max(shape_right) - shape_here,
        operands_here,
        operands_left,
        operands_right,
        operands_left.max(operands_right) - operands_here,
        stem_here,
        stem_left,
        stem_right,
        alike_here,
        alike_left,
        alike_right,
        alike_left.max(alike_right) - alike_here,
        flag(second.operands.contains(names(index))),
        flag(reads_earlier),
        f64::from(first.depth),
        f64::from(second.depth),
        f64::from(second.depth - first.depth),
        flag(right.is_some_and(|r| r.depth == second.depth)),
        flag(left.is_some_and(|l| l.depth == first.depth)),
    ]
}

/// One decision per neighbouring pair of every run in the source.
pub fn decide_source(source: &str, model: &GroupModel) -> Result<Vec<Decision>> {
    let mut decisions = Vec::new();
    for run in declaration_runs(source)? {
        decisions.extend(model.decide(&run)?);
    }
    Ok(decisions)
}

/// What [`divide`] did to one source.
#[derive(Debug, Clone, PartialEq)]
pub struct Divided {
    pub source: String,
    /// 1-based lines, in the source as given, that a blank line was opened above.
    pub opened: Vec<usize>,
    /// Pairs the model was not sure of and left as they were.
    pub unsure: Vec<Decision>,
}

/// Opens every blank line the model is sure of. With `touched`, only runs holding one of those
/// lines are looked at, so code the turn did not write is left as its author laid it out.
pub fn divide(
    source: &str,
    model: &GroupModel,
    touched: Option<&HashSet<usize>>,
) -> Result<Divided> {
    let mut above = BTreeSet::new();
    let mut unsure = Vec::new();
    for run in declaration_runs(source)? {
        let in_scope =
            touched.is_none_or(|lines| run.declarations.iter().any(|d| lines.contains(&d.line)));
        if !in_scope {
            continue;
        }
        for decision in model.decide(&run)? {
            if decision.already_cut {
                continue;
            }
            match decision.verdict {
                Verdict::Cut => {
                    above.insert(decision.line);
                }
                Verdict::Unsure => unsure.push(decision),
                Verdict::Keep => {}
            }
        }
    }
    let (source, _) = open_groups(source, &above)?;
    Ok(Divided {
        source,
        opened: above.into_iter().collect(),
        unsure,
    })
}

/// Opens a blank line above each of the given lines (1-based) that is the second declaration of
/// an undivided pair in a run, and pads the groups on each side of every new blank line to their
/// own columns when the run was padded to begin with. Lines that are not such a pair are left
/// alone. Returns the new source and how many blank lines were opened.
pub fn open_groups(source: &str, above: &BTreeSet<usize>) -> Result<(String, usize)> {
    let runs = declaration_runs(source)?;
    let mut lines: Vec<String> = source.split('\n').map(str::to_string).collect();
    let mut opened: BTreeSet<usize> = BTreeSet::new();
    for run in &runs {
        let new_cuts: Vec<bool> = run
            .declarations
            .iter()
            .zip(&run.cut_before)
            .enumerate()
            .map(|(index, (declaration, cut))| {
                index > 0 && !cut && above.contains(&declaration.line)
            })
            .collect();
        if !new_cuts.iter().any(|cut| *cut) {
            continue;
        }
        opened.extend(
            run.declarations
                .iter()
                .zip(&new_cuts)
                .filter(|(_, cut)| **cut)
                .map(|(d, _)| d.line),
        );
        let padded = was_padded(run, &lines);
        let mut start = 0;
        for end in 1..=run.declarations.len() {
            let boundary = end == run.declarations.len() || run.cut_before[end] || new_cuts[end];
            if !boundary {
                continue;
            }
            let touches_new_cut = new_cuts[start] || (end < new_cuts.len() && new_cuts[end]);
            if padded && touches_new_cut {
                pad_group(&run.declarations[start..end], &mut lines);
            }
            start = end;
        }
    }
    let mut out = Vec::with_capacity(lines.len() + opened.len());
    for (index, line) in lines.into_iter().enumerate() {
        if opened.contains(&(index + 1)) {
            out.push(String::new());
        }
        out.push(line);
    }
    Ok((out.join("\n"), opened.len()))
}

struct Pieces<'a> {
    indent: &'a str,
    type_text: &'a str,
    name: &'a str,
    rest: &'a str,
    rest_spaced: bool,
    padded: bool,
}

fn pieces<'a>(declaration: &Declaration, line: &'a str) -> Option<Pieces<'a>> {
    let before_name = line.get(declaration.column..declaration.name_start)?;
    if !before_name.ends_with(char::is_whitespace) {
        return None;
    }
    let after_name = line.get(declaration.name_end..)?;
    let rest = after_name.trim_start();
    let type_text = before_name.trim_end();
    Some(Pieces {
        indent: line.get(..declaration.column)?,
        type_text,
        name: line.get(declaration.name_start..declaration.name_end)?,
        rest,
        rest_spaced: after_name.len() != rest.len(),
        padded: before_name.len() - type_text.len() > 1 || after_name.len() - rest.len() > 1,
    })
}

fn was_padded(run: &Run, lines: &[String]) -> bool {
    run.declarations
        .iter()
        .any(|d| pieces(d, &lines[d.line - 1]).is_some_and(|p| p.padded))
}

fn pad_group(group: &[Declaration], lines: &mut [String]) {
    let Some(parts) = group
        .iter()
        .map(|d| pieces(d, &lines[d.line - 1]))
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let type_width = parts.iter().map(|p| p.type_text.len()).max().unwrap_or(0);
    let name_width = parts
        .iter()
        .filter(|p| p.rest_spaced)
        .map(|p| p.name.len())
        .max()
        .unwrap_or(0);
    let rewritten: Vec<String> = parts
        .iter()
        .map(|p| {
            if p.rest_spaced {
                format!(
                    "{}{:<type_width$} {:<name_width$} {}",
                    p.indent, p.type_text, p.name, p.rest
                )
            } else {
                format!(
                    "{}{:<type_width$} {}{}",
                    p.indent, p.type_text, p.name, p.rest
                )
            }
        })
        .collect();
    for (declaration, line) in group.iter().zip(rewritten) {
        lines[declaration.line - 1] = line;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: &str = "class Editor\n{\n    static constexpr int seedWidth             = 682;\n    static constexpr int seedHeight            = 500;\n    static constexpr int maximumWindowSide     = 8192;\n    static constexpr int barCanvasGap          = Theme::windowGutter;\n    static constexpr int horizontalGutterCount = 3;\n    static constexpr int verticalGutterCount   = 2;\n\n    static constexpr float openingScale = 2.0f;\n};\n";
    const DIVIDED: &str = "class Editor\n{\n    static constexpr int seedWidth  = 682;\n    static constexpr int seedHeight = 500;\n\n    static constexpr int maximumWindowSide = 8192;\n    static constexpr int barCanvasGap      = Theme::windowGutter;\n\n    static constexpr int horizontalGutterCount = 3;\n    static constexpr int verticalGutterCount   = 2;\n\n    static constexpr float openingScale = 2.0f;\n};\n";

    #[test]
    fn a_run_holds_one_family_and_stops_at_another() {
        let runs = declaration_runs(WHOLE).unwrap();
        assert_eq!(runs.len(), 1);
        let names: Vec<&str> = runs[0]
            .declarations
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "seedWidth",
                "seedHeight",
                "maximumWindowSide",
                "barCanvasGap",
                "horizontalGutterCount",
                "verticalGutterCount"
            ]
        );
        assert!(
            runs[0]
                .declarations
                .iter()
                .all(|d| d.family == "static constexpr int")
        );
        assert!(runs[0].cut_before.iter().all(|cut| !cut));
    }

    #[test]
    fn a_blank_line_inside_a_run_is_read_as_its_cut() {
        let runs = declaration_runs(DIVIDED).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].cut_before, [false, false, true, false, true, false]);
    }

    #[test]
    fn a_comment_or_a_statement_between_declarations_ends_the_run() {
        let source = "void f()\n{\n    int first = 1;\n    int second = 2;\n    // why\n    int third = 3;\n    g();\n    int fourth = 4;\n}\n";
        let runs = declaration_runs(source).unwrap();
        let names: Vec<Vec<&str>> = runs
            .iter()
            .map(|r| r.declarations.iter().map(|d| d.name.as_str()).collect())
            .collect();
        assert_eq!(names, [["first", "second"]]);
    }

    #[test]
    fn const_pointer_reference_and_template_are_families_of_their_own() {
        assert_eq!(type_family("const int "), "const int");
        assert_eq!(type_family("int "), "int");
        assert_eq!(type_family("juce::Component* "), "pointer");
        assert_eq!(type_family("const NodeMap& "), "const reference");
        assert_eq!(type_family("std::vector<const int> "), "std::vector<>");
        assert_eq!(
            type_family("static constexpr float "),
            "static constexpr float"
        );
    }

    #[test]
    fn opening_two_groups_pads_each_to_its_own_columns() {
        let (text, opened) = open_groups(WHOLE, &BTreeSet::from([5, 7])).unwrap();
        assert_eq!(opened, 2);
        assert_eq!(text, DIVIDED);
    }

    #[test]
    fn opening_the_same_groups_again_changes_nothing() {
        let (once, _) = open_groups(WHOLE, &BTreeSet::from([5, 7])).unwrap();
        let (twice, opened) = open_groups(&once, &BTreeSet::from([6, 9])).unwrap();
        assert_eq!(opened, 0);
        assert_eq!(twice, once);
    }

    #[test]
    fn a_line_outside_every_run_is_left_alone() {
        let (text, opened) = open_groups(WHOLE, &BTreeSet::from([1, 3, 10])).unwrap();
        assert_eq!(opened, 0);
        assert_eq!(text, WHOLE);
    }

    #[test]
    fn a_run_that_was_never_padded_is_divided_without_padding() {
        let source =
            "void f()\n{\n    int seedWidth = 1;\n    int seedHeight = 2;\n    int gap = 3;\n}\n";
        let (text, opened) = open_groups(source, &BTreeSet::from([5])).unwrap();
        assert_eq!(opened, 1);
        assert_eq!(
            text,
            "void f()\n{\n    int seedWidth = 1;\n    int seedHeight = 2;\n\n    int gap = 3;\n}\n"
        );
    }

    #[test]
    fn the_bundled_model_rules_a_same_name_pair_out_and_never_opens_one() {
        let model = GroupModel::bundled().unwrap();
        let runs = declaration_runs(WHOLE).unwrap();
        let decisions = model.decide(&runs[0]).unwrap();
        assert_eq!(decisions.len(), 5);
        assert_eq!(
            decisions[0].verdict,
            Verdict::Keep,
            "seedWidth, seedHeight: {}",
            decisions[0].score
        );
        assert_eq!(
            decisions[4].verdict,
            Verdict::Keep,
            "horizontal, vertical GutterCount: {}",
            decisions[4].score
        );
        assert!(decisions[1].score > decisions[0].score && decisions[3].score > decisions[4].score);
    }

    #[test]
    fn a_run_shorter_than_the_minimum_is_not_judged() {
        let model = GroupModel::bundled().unwrap();
        let source =
            "void f()\n{\n    int seedWidth = 1;\n    int gap = 3;\n    int other = 4;\n}\n";
        assert_eq!(model.min_run, 4);
        assert!(decide_source(source, &model).unwrap().is_empty());
    }

    #[test]
    fn divide_looks_only_at_runs_holding_a_touched_line() {
        let model = GroupModel::parse(
            BUNDLED_MODEL,
            r#"{"cut_floor": 0.7, "keep_ceiling": 0.2, "min_run": 4}"#,
        )
        .unwrap();
        let elsewhere = divide(WHOLE, &model, Some(&HashSet::from([10]))).unwrap();
        assert!(elsewhere.opened.is_empty() && elsewhere.unsure.is_empty());
        assert_eq!(elsewhere.source, WHOLE);
        let here = divide(WHOLE, &model, Some(&HashSet::from([4]))).unwrap();
        assert_eq!(here.opened, [5, 7]);
    }

    #[test]
    fn names_split_into_their_words() {
        assert_eq!(name_words("seedWidth"), ["seed", "width"]);
        assert_eq!(name_words("gaindBStartUp"), ["gaind", "b", "start", "up"]);
        assert_eq!(
            name_words("k56kFracPosMax"),
            ["k", "56", "k", "frac", "pos", "max"]
        );
        assert_eq!(name_words("m_localAnchorA"), ["m", "local", "anchor", "a"]);
        assert_eq!(name_words("HTTPServer"), ["http", "server"]);
    }
}
