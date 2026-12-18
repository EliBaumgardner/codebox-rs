//! `codebox-tree`: runs a project's decision trees, measures them and runs its flow on agent hook events,
//! as `treejev run`, CodeBox's `tree-eval split|run|compare` and `treejev hook` do, on the same tree files,
//! flows, datasets and output files.
//!
//! ```text
//! codebox-tree run <tree> [--root DIR] [--state JSON | --state-file FILE] [--units JSON] [--mock] [--json]
//! codebox-tree eval split --dataset FILE --out FILE --seed N --test-fraction F
//! codebox-tree eval run --dataset FILE --tree ID --root DIR --split dev|test --out DIR
//!                       [--final] [--allow-retest] [--workers N] [--note TEXT] [--cache DIR] [--mock]
//! codebox-tree eval compare --a RUN_DIR --b RUN_DIR
//! codebox-tree hook <claude|agy> [event] [tree] [--mock|--live]   (payload on stdin)
//! codebox-tree [--root DIR] ledger|align|realign ...                (CodeBox's tree-eval ledger commands)
//! codebox-tree turn --prompt TEXT [--root DIR] [--session ID] [--reply TEXT] [--mock]
//! ```
//!
//! `turn` prints what the harness's own flow decides when a turn starts in a project, in-process, as the agent
//! loop gets it; `hook` speaks an outside agent's hook protocol and exists to compare the flow runtime with TreeJev.

use std::collections::HashMap;
use std::fs;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, anyhow, bail};
use codebox_runtime::flow::lane::normalize_antigravity_payload;
use codebox_runtime::flow::plugins::{installed_plugins_path, resolve_plugin_path};
use codebox_runtime::flow::project::project_root_for;
use codebox_runtime::flow::turn_record::global_dir;
use codebox_runtime::flow::{FlowHarness, LaneOptions, run_lane};
use codebox_runtime::ledger::run_ledger_command_with_stdin;
use codebox_runtime::trees::eval::{
    RunOptions, compare, compare_text, read_jsonl, run_eval, split_rows,
};
use codebox_runtime::trees::py::json_dumps;
use codebox_runtime::trees::{
    Evaluator, LiveJev, State, load_tree, read_file_fields, run_tree, run_tree_over_units,
    trees_dir_for,
};
use serde_json::Value;

const USAGE: &str = "usage:
  codebox-tree run <tree> [--root DIR] [--state JSON | --state-file FILE] [--units JSON] [--mock] [--json]
  codebox-tree eval split --dataset FILE --out FILE --seed N --test-fraction F
  codebox-tree eval run --dataset FILE --tree ID --root DIR --split dev|test --out DIR
                        [--final] [--allow-retest] [--workers N] [--note TEXT] [--cache DIR] [--mock]
  codebox-tree eval compare --a RUN_DIR --b RUN_DIR
  codebox-tree hook <claude|agy> [event] [tree] [--mock|--live]   (payload on stdin)
  codebox-tree [--root DIR] ledger|align|realign ...                (CodeBox's tree-eval ledger commands)
  codebox-tree turn --prompt TEXT [--root DIR] [--session ID] [--reply TEXT] [--mock]";

const SWITCHES: [&str; 6] = [
    "--mock",
    "--live",
    "--json",
    "--final",
    "--allow-retest",
    "--help",
];

const HOOK_EVENTS: [&str; 6] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreInvocation",
    "PreToolUse",
    "PostToolUse",
    "Stop",
];

struct Args {
    positional: Vec<String>,
    values: HashMap<String, String>,
    switches: Vec<String>,
}

impl Args {
    fn parse(raw: &[String]) -> Result<Args> {
        let mut args = Args {
            positional: Vec::new(),
            values: HashMap::new(),
            switches: Vec::new(),
        };
        let mut rest = raw.iter();
        while let Some(word) = rest.next() {
            if SWITCHES.contains(&word.as_str()) {
                args.switches.push(word.clone());
            } else if let Some(name) = word.strip_prefix("--") {
                let value = rest
                    .next()
                    .ok_or_else(|| anyhow!("--{name} needs a value"))?;
                args.values.insert(name.to_string(), value.clone());
            } else {
                args.positional.push(word.clone());
            }
        }
        Ok(args)
    }

    fn has(&self, switch: &str) -> bool {
        self.switches.iter().any(|s| s == switch)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    fn required(&self, name: &str) -> Result<&str> {
        self.value(name)
            .ok_or_else(|| anyhow!("--{name} is required"))
    }
}

fn global_config_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".treejev"))
        .unwrap_or_default()
}

fn read_state(args: &Args) -> Result<State> {
    let text = match (args.value("state"), args.value("state-file")) {
        (Some(json), _) => json.to_string(),
        (None, Some(file)) => {
            fs::read_to_string(file).with_context(|| format!("reading {file}"))?
        }
        (None, None) => "{}".to_string(),
    };
    serde_json::from_str(&text).context("the state is not a JSON object")
}

async fn run_command(args: &Args) -> Result<ExitCode> {
    let tree_id = args
        .positional
        .get(1)
        .ok_or_else(|| anyhow!("run needs a tree id"))?;
    let root = PathBuf::from(args.value("root").unwrap_or("."));
    let Some(trees_dir) = trees_dir_for(&root) else {
        bail!("no trees folder at or above {}", root.display());
    };
    let graph = load_tree(&trees_dir, tree_id)
        .with_context(|| format!("Error running tree \"{tree_id}\""))?;
    let evaluator = match LiveJev::from_config(&root, &global_config_dir()) {
        Some(jev) if !args.has("--mock") => Evaluator::Live(jev),
        _ => Evaluator::Mock,
    };
    let (state, unreadable) = read_file_fields(&read_state(args)?);
    if !unreadable.is_empty() {
        eprintln!(
            "[TreeJev: {tree_id} | Not run: file unreadable]\n{}",
            unreadable.join("\n")
        );
        return Ok(ExitCode::FAILURE);
    }
    if let Some(units) = args.value("units") {
        let units: Vec<Value> =
            serde_json::from_str(units).context("--units is not a JSON list")?;
        let report =
            run_tree_over_units(&graph, tree_id, &units, &state, &evaluator, 50, 8).await?;
        println!(
            "{}\n{}",
            report.header(),
            serde_json::to_string_pretty(&report.to_json())?
        );
        return Ok(ExitCode::SUCCESS);
    }
    let result = run_tree(&graph, tree_id, &state, &evaluator, 50).await;
    if args.has("--json") {
        println!("{}", result.to_json());
    } else {
        println!("{}", result.report());
    }
    Ok(ExitCode::SUCCESS)
}

fn split_command(args: &Args) -> Result<ExitCode> {
    let rows = read_jsonl(Path::new(args.required("dataset")?))?;
    let seed: i64 = args
        .required("seed")?
        .parse()
        .context("--seed is not an integer")?;
    let fraction: f64 = args
        .required("test-fraction")?
        .parse()
        .context("--test-fraction is not a number")?;
    let out = PathBuf::from(args.required("out")?);
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let text: String = split_rows(&rows, seed, fraction)
        .iter()
        .map(|row| json_dumps(row, false, None) + "\n")
        .collect();
    fs::write(&out, text)?;
    Ok(ExitCode::SUCCESS)
}

async fn eval_run_command(args: &Args) -> Result<ExitCode> {
    let split = args.required("split")?;
    if split != "dev" && split != "test" {
        bail!("--split is dev or test");
    }
    let options = RunOptions {
        dataset: PathBuf::from(args.required("dataset")?),
        tree: args.required("tree")?.to_string(),
        root: PathBuf::from(args.required("root")?),
        split: split.to_string(),
        out: PathBuf::from(args.required("out")?),
        final_run: args.has("--final"),
        allow_retest: args.has("--allow-retest"),
        workers: args
            .value("workers")
            .map(str::parse)
            .transpose()
            .context("--workers is not a number")?
            .unwrap_or(8),
        note: args.value("note").unwrap_or("").to_string(),
        cache: args.value("cache").map(PathBuf::from),
        mock: args.has("--mock"),
        global_config_dir: global_config_dir(),
    };
    let outcome = run_eval(&options, chrono::Local::now().naive_local()).await?;
    print!("{}", outcome.stdout);
    eprint!("{}", outcome.stderr);
    std::io::stdout().flush()?;
    Ok(ExitCode::from(u8::try_from(outcome.code).unwrap_or(1)))
}

fn compare_command(args: &Args) -> Result<ExitCode> {
    let a = read_jsonl(&Path::new(args.required("a")?).join("results.jsonl"))?;
    let b = read_jsonl(&Path::new(args.required("b")?).join("results.jsonl"))?;
    match compare(&a, &b) {
        Ok(comparison) => {
            print!("{}", compare_text(&comparison));
            Ok(ExitCode::SUCCESS)
        }
        Err(e) => {
            eprintln!("{e}");
            Ok(ExitCode::from(2))
        }
    }
}

fn read_stdin() -> String {
    let mut raw = String::new();
    if !std::io::stdin().is_terminal() {
        let _ = std::io::stdin().read_to_string(&mut raw);
    }
    raw
}

async fn hook_command(args: &Args) -> Result<ExitCode> {
    let agent = match args.positional.get(1).map(String::as_str) {
        Some("claude") => "claude",
        Some("agy" | "antigravity" | "gemini") => "agy",
        _ => {
            eprintln!("Usage: codebox-tree hook <claude|agy> [event] [tree-id] [--mock|--live]");
            return Ok(ExitCode::FAILURE);
        }
    };
    let rest = &args.positional[2..];
    let explicit_event = rest
        .iter()
        .find(|word| HOOK_EVENTS.contains(&word.as_str()))
        .map(String::as_str);
    let explicit_tree_id = rest
        .iter()
        .find(|word| !HOOK_EVENTS.contains(&word.as_str()))
        .cloned();
    let raw = read_stdin();
    let raw_payload: Value = serde_json::from_str(raw.trim())
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Default::default()));
    let mut payload = if agent == "agy" {
        normalize_antigravity_payload(&raw_payload, explicit_event)
    } else {
        raw_payload
    };
    if let (Some(event), Some(object)) = (explicit_event, payload.as_object_mut())
        && !object
            .get("hook_event_name")
            .is_some_and(|name| name.as_str().is_some_and(|n| !n.is_empty()))
    {
        object.insert(
            "hook_event_name".to_string(),
            Value::String(event.to_string()),
        );
    }
    let root = project_root_for(&std::env::current_dir()?);
    let live = LiveJev::from_config(&root, &global_config_dir());
    let evaluator = match (live, args.has("--mock")) {
        (Some(jev), false) => Evaluator::Live(jev),
        _ => Evaluator::Mock,
    };
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let options = LaneOptions {
        agent: agent.to_string(),
        explicit_tree_id,
        evaluator,
        resuming: false,
        global_dir: global_dir(),
        temp_dir: std::env::temp_dir(),
        plugins_file: installed_plugins_path(&home),
        flow_id: None,
        tree_tool: None,
    };
    let result = run_lane(&payload, &options).await;
    print!("{}", serde_json::to_string(&result.output)?);
    std::io::stdout().flush()?;
    Ok(ExitCode::SUCCESS)
}

async fn turn_command(args: &Args) -> Result<ExitCode> {
    let root = match args.value("root") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::current_dir()?,
    };
    let session = args.value("session").unwrap_or("codebox-tree-turn");
    let Some(harness) =
        FlowHarness::discover(&root, session).map_err(|failure| anyhow!("{failure}"))?
    else {
        bail!(
            "the project at {} names no flow for this harness (harnessFlows.codebox in its config)",
            root.display()
        );
    };
    let harness = if args.has("--mock") {
        harness.with_evaluator(Evaluator::Mock)
    } else {
        harness
    };
    let start = harness
        .turn_start(args.required("prompt")?, args.value("reply"))
        .await
        .map_err(|failure| anyhow!("{failure}"))?;
    let shown = serde_json::json!({
        "flow": harness.flow_id,
        "liveModel": harness.is_live(),
        "action": start.action,
        "writes": start.writes,
        "guardrails": start.guardrails,
        "values": start.values,
        "checksOwed": start.checks_owed,
        "treesDeferred": start.trees_deferred,
        "refusal": start.refusal,
        "stop": start.stop,
        "reports": start.reports,
        "context": start.context,
    });
    println!("{}", serde_json::to_string_pretty(&shown)?);
    Ok(ExitCode::SUCCESS)
}

async fn dispatch(args: &Args) -> Result<ExitCode> {
    let words: Vec<&str> = args.positional.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["run", ..] => run_command(args).await,
        ["eval", "split"] => split_command(args),
        ["eval", "run"] => eval_run_command(args).await,
        ["eval", "compare"] => compare_command(args),
        ["hook", ..] => hook_command(args).await,
        ["turn"] => turn_command(args).await,
        _ => {
            eprintln!("{USAGE}");
            Ok(ExitCode::from(2))
        }
    }
}

fn ledger_command(raw: &[String]) -> ExitCode {
    let (root, argv) = match raw {
        [flag, root, rest @ ..] if flag == "--root" => (PathBuf::from(root), rest),
        [flag, rest @ ..] if flag.starts_with("--root=") => {
            (PathBuf::from(&flag["--root=".len()..]), rest)
        }
        _ => {
            let given = std::env::var_os("TREEJEV_PROJECT_DIR")
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from);
            (
                given.unwrap_or_else(|| std::env::current_dir().unwrap_or_default()),
                raw,
            )
        }
    };
    let root = fs::canonicalize(&root).unwrap_or(root);
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let plugin = std::env::var_os("TREEJEV_PLUGIN_CODEBOX")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| resolve_plugin_path("codebox", &root, &installed_plugins_path(&home)));
    let tree_eval = plugin
        .map(|dir| dir.join("bin").join("tree-eval"))
        .unwrap_or_else(|| PathBuf::from("tree-eval"));
    let reads_stdin = argv.first().is_some_and(|group| group == "ledger")
        && argv.get(1).is_some_and(|command| command == "line")
        && argv
            .iter()
            .any(|word| word.starts_with("--turn-file") || word.starts_with("--turn"));
    let stdin = if reads_stdin && !std::io::stdin().is_terminal() {
        Some(read_stdin())
    } else {
        None
    };
    let out =
        run_ledger_command_with_stdin(argv, &root, &tree_eval.to_string_lossy(), stdin.as_deref());
    print!("{}", out.stdout);
    eprint!("{}", out.stderr);
    let _ = std::io::stdout().flush();
    ExitCode::from(u8::try_from(out.code).unwrap_or(1))
}

#[tokio::main]
async fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let group = raw
        .iter()
        .position(|word| !word.starts_with("--root"))
        .map(|index| {
            if index > 0 && raw[0] == "--root" {
                2
            } else {
                index
            }
        });
    if group
        .and_then(|index| raw.get(index))
        .is_some_and(|word| matches!(word.as_str(), "ledger" | "align" | "realign"))
    {
        return ledger_command(&raw);
    }
    let result = match Args::parse(&raw) {
        Ok(args) => dispatch(&args).await,
        Err(e) => Err(e),
    };
    result.unwrap_or_else(|e| {
        eprintln!("{e:#}");
        ExitCode::FAILURE
    })
}
