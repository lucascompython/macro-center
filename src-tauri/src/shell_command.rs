use rapidhash::RapidHashMap;
use serde::Serialize;
use std::time::Duration;
use tauri_plugin_shell::ShellExt;
use tauri_plugin_shell::process::CommandEvent;

const DEFAULT_OUTPUT_LIMIT: usize = 1024 * 1024;
const MAX_OUTPUT_LIMIT: usize = 16 * DEFAULT_OUTPUT_LIMIT;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellCommandOutput {
    exit_code: Option<i32>,
    stdout: String,
    stderr: String,
    truncated: bool,
}

fn parse_command_line(command: &str) -> Result<Vec<String>, String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut in_token = false;

    for char_ in command.chars() {
        if let Some(quote_char) = quote {
            if char_ == quote_char {
                quote = None;
            } else {
                current.push(char_);
            }
            in_token = true;
            continue;
        }

        if char_ == '"' || char_ == '\'' {
            quote = Some(char_);
            in_token = true;
            continue;
        }

        if char_.is_whitespace() {
            if in_token {
                parts.push(std::mem::take(&mut current));
                in_token = false;
            }
            continue;
        }

        current.push(char_);
        in_token = true;
    }

    if quote.is_some() {
        return Err("Unclosed quote in command.".to_string());
    }
    if in_token {
        parts.push(current);
    }

    Ok(parts)
}

fn parse_shell_env(raw: &str) -> Result<Vec<(String, String)>, String> {
    let env = raw.trim();
    if env.is_empty() {
        return Ok(Vec::new());
    }

    if env.starts_with('{') {
        let parsed: RapidHashMap<String, String> =
            serde_json::from_str(env).map_err(|error| error.to_string())?;
        let mut entries = Vec::with_capacity(parsed.len());
        for (key, value) in parsed {
            if !key.is_empty() {
                entries.push((key, value));
            }
        }
        return Ok(entries);
    }

    let split_on_whitespace = !env.as_bytes().contains(&b'\n') && !env.as_bytes().contains(&b';');
    let bytes = env.as_bytes();
    let mut entries = Vec::new();
    let mut segment_start = 0;

    for index in 0..=bytes.len() {
        let at_end = index == bytes.len();
        let separator = if at_end {
            true
        } else if split_on_whitespace {
            bytes[index].is_ascii_whitespace()
        } else {
            bytes[index] == b'\n' || bytes[index] == b'\r' || bytes[index] == b';'
        };

        if !separator {
            continue;
        }

        let segment = env[segment_start..index].trim();
        segment_start = index + 1;
        if segment.is_empty() {
            continue;
        }

        if let Some(separator_index) = segment.find('=') {
            if separator_index == 0 {
                continue;
            }
            entries.push((
                segment[..separator_index].trim().to_string(),
                segment[separator_index + 1..].to_string(),
            ));
        }
    }

    Ok(entries)
}

fn append_limited(stream: &mut Vec<u8>, bytes: &[u8], limit: usize) -> bool {
    let count = bytes.len().min(limit.saturating_sub(stream.len()));
    stream.extend_from_slice(&bytes[..count]);
    count < bytes.len()
}

fn decode_output(bytes: Vec<u8>, limit: usize, truncated: &mut bool) -> String {
    // Invalid bytes can expand to three-byte replacement characters.
    let mut text = String::from_utf8(bytes)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    if text.len() > limit {
        text.truncate(text.floor_char_boundary(limit));
        *truncated = true;
    }
    text
}

// Keep consuming events after the limit so a child cannot block on a full pipe.
async fn collect_output(
    mut rx: tauri::async_runtime::Receiver<CommandEvent>,
    timeout_ms: u64,
    limit: usize,
) -> Result<ShellCommandOutput, String> {
    let mut output = ShellCommandOutput::default();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let drain = async {
        while let Some(event) = rx.recv().await {
            match event {
                CommandEvent::Stdout(bytes) => {
                    output.truncated |= append_limited(&mut stdout, &bytes, limit)
                }
                CommandEvent::Stderr(bytes) => {
                    output.truncated |= append_limited(&mut stderr, &bytes, limit)
                }
                CommandEvent::Terminated(payload) => {
                    output.exit_code = payload.code;
                    break;
                }
                CommandEvent::Error(error) => return Err(error),
                _ => {}
            }
        }
        Ok(())
    };
    if timeout_ms == 0 {
        drain.await?;
    } else {
        match tokio::time::timeout(Duration::from_millis(timeout_ms), drain).await {
            Ok(result) => result?,
            Err(_) => {
                output.exit_code = Some(124);
                stderr.clear();
                output.truncated |= append_limited(
                    &mut stderr,
                    format!("Command timed out after {timeout_ms}ms").as_bytes(),
                    limit,
                );
            }
        }
    }
    output.stdout = decode_output(stdout, limit, &mut output.truncated);
    output.stderr = decode_output(stderr, limit, &mut output.truncated);
    Ok(output)
}

fn spawn_background_command(
    command: tauri_plugin_shell::process::Command,
    timeout_ms: u64,
) -> Result<(), String> {
    let (mut events, child) = command
        .set_process_group(true)
        .kill_on_drop(true)
        .set_raw_out(true)
        .spawn()
        .map_err(|error| error.to_string())?;
    // Drain output without accumulating it. The session owns this task, so
    // emergency stop also terminates children of background commands.
    tokio::task::spawn_local(async move {
        let drain = async {
            while let Some(event) = events.recv().await {
                if matches!(event, CommandEvent::Terminated(_)) {
                    break;
                }
            }
        };
        if timeout_ms == 0 {
            drain.await;
        } else {
            let _ = tokio::time::timeout(Duration::from_millis(timeout_ms), drain).await;
        }
        drop(child);
    });
    Ok(())
}

pub async fn execute_shell_command(
    app: &tauri::AppHandle,
    command: String,
    timeout_ms: u64,
    env: String,
    cwd: String,
    run_in_background: bool,
    output_limit: Option<u64>,
) -> Result<ShellCommandOutput, String> {
    let mut parts = parse_command_line(&command)?;
    if parts.is_empty() {
        return Ok(ShellCommandOutput {
            exit_code: Some(1),
            stderr: "No command specified.".to_string(),
            ..Default::default()
        });
    }

    let program = std::mem::take(&mut parts[0]);
    let envs = parse_shell_env(&env)?;
    let cwd = cwd.trim();
    let mut shell_command = app.shell().command(program);

    if parts.len() > 1 {
        shell_command = shell_command.args(parts.into_iter().skip(1));
    }
    if !envs.is_empty() {
        shell_command = shell_command.envs(envs);
    }
    if !cwd.is_empty() {
        shell_command = shell_command.current_dir(cwd);
    }

    if run_in_background {
        spawn_background_command(shell_command, timeout_ms)?;
        return Ok(ShellCommandOutput::default());
    }

    // Keep ownership across await. A timeout or cancelled execution drops the
    // process group guard even if the output receiver is still active.
    let (events, child) = shell_command
        .set_process_group(true)
        .kill_on_drop(true)
        .set_raw_out(true)
        .spawn()
        .map_err(|error| error.to_string())?;
    let limit = output_limit
        .unwrap_or(DEFAULT_OUTPUT_LIMIT as u64)
        .min(MAX_OUTPUT_LIMIT as u64);
    let result = collect_output(events, timeout_ms, limit as usize).await;
    drop(child);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    #[test]
    fn output_cap_handles_split_characters_and_zero_limits() {
        let mut bytes = Vec::new();
        assert!(append_limited(&mut bytes, b"ignored", 0));
        assert!(bytes.is_empty());
        assert!(append_limited(&mut bytes, "aé".as_bytes(), 2));
        let mut truncated = false;
        assert_eq!(decode_output(bytes, 2, &mut truncated), "a");
        assert!(truncated);
    }

    #[tokio::test]
    async fn capped_streams_are_independent_and_keep_draining() {
        let (tx, rx) = mpsc::channel(1);
        let (output, _) = tokio::join!(collect_output(rx, 0, 4), async move {
            for event in [
                CommandEvent::Stdout(b"abc".to_vec()),
                CommandEvent::Stdout(b"def".to_vec()),
                CommandEvent::Stdout(b"more".to_vec()),
                CommandEvent::Stderr(b"error".to_vec()),
                CommandEvent::Terminated(tauri_plugin_shell::process::TerminatedPayload {
                    code: Some(7),
                    signal: None,
                }),
            ] {
                tx.send(event).await.unwrap();
            }
        });
        let result = output.unwrap();
        assert_eq!(result.stdout, "abcd");
        assert_eq!(result.stderr, "erro");
        assert_eq!(result.exit_code, Some(7));
        assert!(result.truncated);
    }

    #[tokio::test(start_paused = true)]
    async fn timeout_retains_partial_stdout_and_closes_receiver() {
        let (tx, rx) = mpsc::channel(1);
        tx.send(CommandEvent::Stdout(b"partial".to_vec()))
            .await
            .unwrap();
        let result = collect_output(rx, 10, DEFAULT_OUTPUT_LIMIT).await.unwrap();
        assert_eq!(result.exit_code, Some(124));
        assert_eq!(result.stdout, "partial");
        assert!(result.stderr.contains("timed out"));
        assert!(!result.truncated);
        assert!(tx.is_closed());
    }

    #[tokio::test]
    async fn cancelling_collection_closes_the_pipe() {
        let (tx, rx) = mpsc::channel(1);
        let task = tokio::spawn(collect_output(rx, 0, DEFAULT_OUTPUT_LIMIT));
        tokio::task::yield_now().await;
        task.abort();
        assert!(task.await.err().unwrap().is_cancelled());
        assert!(tx.is_closed());
    }
}
