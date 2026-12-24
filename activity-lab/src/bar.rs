//! Talks to the running bar over its socket, as `shoji-bar-4 msg` does.

use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

/// What everything of the lab is called in the bar begins with this, so that it can be taken back
/// without touching what is real.
pub const OURS: &str = "lab-";

fn socket() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
    dir.join(format!("shoji-bar-4.{display}.sock"))
}

/// Sends one command and gives back what the bar says to it.
pub fn send(line: &str) -> Result<String, String> {
    let gone = |_| "The bar isn't running".to_owned();
    let mut stream = UnixStream::connect(socket()).map_err(gone)?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    writeln!(stream, "{line}").map_err(gone)?;
    let mut answer = String::new();
    BufReader::new(stream)
        .read_line(&mut answer)
        .map_err(|_| "The bar doesn't answer".to_owned())?;
    let answer = answer.trim();
    match answer.strip_prefix("ok") {
        Some(said) if said.is_empty() || said.starts_with(' ') => Ok(said.trim().to_owned()),
        _ => Err(format!("The bar says: {answer}")),
    }
}

pub fn send_json(command: &str, v: &Value) -> Result<String, String> {
    send(&format!("{command} {v}"))
}

/// Whether a bar listens. Asked of the system and not of the bar, which has better things to do.
pub fn is_running() -> bool {
    let path = socket();
    let path = path.to_string_lossy();
    std::fs::read_to_string("/proc/net/unix")
        .is_ok_and(|all| all.lines().any(|l| l.ends_with(&*path)))
}

/// Whether a pill is on in the bar's settings, which are only read. `keys` all have to be.
pub fn is_on(settings: &Value, keys: &[&str]) -> bool {
    keys.iter().all(|k| {
        settings
            .pointer(&format!("/live_activities/{k}"))
            .and_then(Value::as_bool)
            .unwrap_or(true)
    })
}

pub fn settings() -> Value {
    let dir = std::env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")));
    dir.and_then(|d| std::fs::read_to_string(d.join("shoji-bar-4/settings.json")).ok())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// The `(first, second)` fields of every entry in a list the bar gives, for ours only.
fn ours(list: &str, id: &str, other: &str) -> Vec<(String, String)> {
    let v: Value = serde_json::from_str(list).unwrap_or_default();
    let text = |e: &Value, k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
    v.as_array()
        .into_iter()
        .flatten()
        .map(|e| (text(e, id), text(e, other)))
        .filter(|(id, _)| id.starts_with(OURS))
        .collect()
}

/// Takes back the sessions and scripted pills of the lab, and no others.
pub fn take_back_all() {
    if let Ok(list) = send("ai list") {
        for (task, provider) in ours(&list, "task_id", "provider") {
            let _ = send(&format!("ai remove {provider} {task}"));
        }
    }
    if let Ok(list) = send("activity list") {
        for (id, _) in ours(&list, "id", "title") {
            let _ = send(&format!("activity remove {id}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_the_labs_is_taken_back() {
        let list = r#"[{"provider":"claude-desktop","task_id":"real"},
                       {"provider":"codex","task_id":"lab-3-a"}]"#;
        assert_eq!(
            ours(list, "task_id", "provider"),
            vec![("lab-3-a".to_owned(), "codex".to_owned())]
        );
        assert!(ours("nonsense", "id", "title").is_empty());
    }

    #[test]
    fn a_pill_is_on_unless_the_settings_say_otherwise() {
        let v = serde_json::json!({"live_activities": {"progress": true, "progress_kio": false}});
        assert!(is_on(&v, &["progress"]));
        assert!(!is_on(&v, &["progress", "progress_kio"]));
        assert!(is_on(&Value::Null, &["gpu"]));
    }
}
