//! Running a flow command, as TreeJev's `src/flow/commands.ts` does: under bash in the project folder, with
//! the hook payload on stdin and values only in the environment.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use indexmap::IndexMap;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommandResult {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

fn spawn_reader<R: Read + Send + 'static>(mut reader: R) -> (Arc<Mutex<Vec<u8>>>, Receiver<()>) {
    let buf = Arc::new(Mutex::new(Vec::new()));
    let buf_clone = Arc::clone(&buf);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if let Ok(mut guard) = buf_clone.lock() {
                        guard.extend_from_slice(&chunk[..n]);
                    }
                }
            }
        }
        let _ = tx.send(());
    });
    (buf, rx)
}

fn read_lossy(buf: &Arc<Mutex<Vec<u8>>>) -> String {
    buf.lock()
        .map(|guard| String::from_utf8_lossy(&guard).into_owned())
        .unwrap_or_default()
}

fn pipe_wait(timed_out: bool, deadline: Instant) -> Duration {
    if timed_out {
        return Duration::from_millis(50);
    }
    deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(50))
}

pub fn run_flow_command(
    command: &str,
    cwd: &Path,
    env: &IndexMap<String, String>,
    stdin: &str,
    timeout_ms: u64,
) -> CommandResult {
    let Ok(mut child) = Command::new("bash")
        .arg("-c")
        .arg(command)
        .current_dir(cwd)
        .envs(env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return CommandResult {
            code: 1,
            stdout: String::new(),
            stderr: String::new(),
            timed_out: false,
        };
    };

    if let Some(mut child_stdin) = child.stdin.take() {
        let input = stdin.as_bytes().to_vec();
        std::thread::spawn(move || {
            let _ = child_stdin.write_all(&input);
        });
    }

    let stdout_pipe = child.stdout.take().map(spawn_reader);
    let stderr_pipe = child.stderr.take().map(spawn_reader);

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut sleep_ms = 1u64;
    let (code, timed_out) = loop {
        match child.try_wait() {
            Ok(Some(status)) => break (status.code().unwrap_or(1), false),
            Ok(None) => {
                let now = Instant::now();
                if now >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break (1, true);
                }
                let remaining = deadline.saturating_duration_since(now);
                std::thread::sleep(Duration::from_millis(sleep_ms).min(remaining));
                sleep_ms = (sleep_ms * 2).min(10);
            }
            Err(_) => break (1, false),
        }
    };

    let stdout = match stdout_pipe {
        Some((buf, rx)) => {
            let _ = rx.recv_timeout(pipe_wait(timed_out, deadline));
            read_lossy(&buf)
        }
        None => String::new(),
    };
    let stderr = match stderr_pipe {
        Some((buf, rx)) => {
            let _ = rx.recv_timeout(pipe_wait(timed_out, deadline));
            read_lossy(&buf)
        }
        None => String::new(),
    };

    CommandResult {
        code,
        stdout,
        stderr,
        timed_out,
    }
}

pub fn tail_lines(text: &str, count: usize) -> String {
    let trimmed = text.trim_end();
    if count == 0 {
        return trimmed.to_string();
    }
    let lines: Vec<&str> = trimmed.split('\n').collect();
    let start = lines.len().saturating_sub(count);
    lines[start..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_command_behavior() {
        let cwd = std::env::temp_dir();
        let mut env = IndexMap::new();
        env.insert("TREEJEV_TEST_VAR".to_string(), "ok_val".to_string());

        let res = run_flow_command(
            "echo \"$TREEJEV_TEST_VAR\"; echo err >&2; exit 7",
            &cwd,
            &env,
            "",
            5000,
        );
        assert_eq!(res.code, 7);
        assert_eq!(res.stdout, "ok_val\n");
        assert_eq!(res.stderr, "err\n");
        assert!(!res.timed_out);

        let big = "x".repeat(512 * 1024);
        let res_big = run_flow_command("cat", &cwd, &env, &big, 5000);
        assert_eq!(res_big.code, 0);
        assert!(!res_big.timed_out);
        assert_eq!(res_big.stdout.len(), big.len());

        let start = Instant::now();
        let res_to = run_flow_command("echo before; sleep 5", &cwd, &env, "", 80);
        assert!(res_to.timed_out);
        assert_eq!(res_to.code, 1);
        assert!(start.elapsed() < Duration::from_secs(2));

        let res_sig = run_flow_command("kill -9 $$", &cwd, &env, "", 5000);
        assert_eq!(res_sig.code, 1);
        assert!(!res_sig.timed_out);

        let res_bytes = run_flow_command("printf '\\377\\376'", &cwd, &env, "", 5000);
        assert_eq!(res_bytes.code, 0);
        assert_eq!(res_bytes.stdout, "\u{FFFD}\u{FFFD}");

        let start = Instant::now();
        let res_bg = run_flow_command("echo out; sleep 5 &", &cwd, &env, "", 300);
        assert_eq!(res_bg.code, 0);
        assert_eq!(res_bg.stdout, "out\n");
        assert!(start.elapsed() < Duration::from_secs(2));

        assert_eq!(tail_lines("a\nb\nc", 0), "a\nb\nc");
    }
}
