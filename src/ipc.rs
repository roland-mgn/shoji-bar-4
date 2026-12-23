//! Commands from outside, such as the compositor's key bindings, over a socket in
//! `$XDG_RUNTIME_DIR`:
//!
//! ```text
//! shoji-bar-4 msg toggle launcher [OUTPUT]
//! shoji-bar-4 msg toggle control-center [OUTPUT]   (or quick-settings)
//! shoji-bar-4 msg toggle notification-center [OUTPUT]
//! shoji-bar-4 msg toggle display [OUTPUT]
//! shoji-bar-4 msg toggle wallpaper [OUTPUT]
//! shoji-bar-4 msg toggle calendar [OUTPUT]
//! shoji-bar-4 msg toggle clipboard [OUTPUT]
//! shoji-bar-4 msg toggle media [OUTPUT]
//! shoji-bar-4 msg toggle live-activity [OUTPUT]
//! shoji-bar-4 msg ai json <JSON> | remove <provider> [task_id] | clear | list
//! shoji-bar-4 msg activity set <id> [--title ...] [--trailing ...] [--body ...] [--progress 0..100] [--accent #RRGGBB] [--icon NAME] [--priority 0..100] [--ttl SECS] [--cmd ...]
//! shoji-bar-4 msg activity json <JSON>
//! shoji-bar-4 msg activity remove <id> | clear | unhide | list
//! shoji-bar-4 msg close
//! shoji-bar-4 msg lock
//! shoji-bar-4 msg theme dark|light|auto|toggle
//! shoji-bar-4 msg quit
//! shoji-bar-4 msg status
//! ```
//!
//! `shoji-bar-4 pick-source` asks which screen or window to share (see [`crate::source_picker`]);
//! its connection stays open until someone chooses.
//!
//! Without an output, a panel opens where the window with the keyboard is.

use crate::panels::{self, Panel};
use crate::settings::{ThemeMode, settings};
use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

pub fn socket() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
    dir.join(format!("shoji-bar-4.{display}.sock"))
}

/// Sends a command to the running shell and prints what it says.
pub fn send(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let mut stream = UnixStream::connect(socket())?;
    writeln!(stream, "{}", args.join(" "))?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer)?;
    let answer = answer.trim();
    match answer.strip_prefix("ok") {
        Some(said) if said.is_empty() || said.starts_with(' ') => {
            if !said.is_empty() {
                println!("{}", said.trim_start());
            }
            Ok(())
        }
        _ => Err(answer.to_owned().into()),
    }
}

/// Listens for commands. Call once, from the root.
pub fn serve() {
    let path = socket();
    // Someone else listening means another shell is running; a file with no one behind it is left
    // over from one that died.
    if UnixStream::connect(&path).is_ok() {
        eprintln!("shoji-bar-4: another one is running at {}", path.display());
        std::process::exit(1);
    }
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("shoji-bar-4: no commands from outside: {e}");
            return;
        }
    };
    let picks = crate::source_picker::install();
    let to_ui = ui_channel(
        move |(line, answer): (String, std::sync::mpsc::Sender<String>)| {
            let _ = answer.send(match run(&line) {
                Ok(said) if said.is_empty() => "ok".into(),
                Ok(said) => format!("ok {said}"),
                Err(e) => e,
            });
        },
    );
    let _ = std::thread::Builder::new()
        .name("shoji-bar-4 ipc".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).is_err() {
                    continue;
                }
                if let Some(json) = line.trim().strip_prefix("pick-source ") {
                    crate::source_picker::serve(stream, json.to_owned(), picks.clone());
                    continue;
                }
                let (tx, rx) = std::sync::mpsc::channel();
                to_ui.send((line.trim().to_owned(), tx));
                let answer = rx
                    .recv_timeout(std::time::Duration::from_secs(2))
                    .unwrap_or_else(|_| "no answer".into());
                let _ = writeln!(&stream, "{answer}");
            }
        });
}

/// What could keep the shell busy, on one line, for `scripts/cpu-report.sh`.
fn status() -> String {
    let panel = panels::current().map_or("none".into(), |(output, panel)| {
        format!("{panel:?}@{output}")
    });
    let playing = media()
        .current()
        .map_or("none".into(), |p| format!("{:?}", p.status));
    let notifications = crate::notify::server().map_or("off".into(), |s| {
        format!(
            "{}/{} unseen={}",
            crate::notify::visible_popups(&s).len(),
            crate::notify::notifications().len(),
            crate::notify::unseen_count()
        )
    });
    let (vis_activities, total_activities) = crate::live_activities::counts();
    format!(
        "panel={panel} ticking={} media={playing} popups/notifications={notifications} \
         activities={vis_activities}/{total_activities} ai={} \
         windows={} workspaces={} tray={} dark={}",
        crate::ui::ticking(),
        crate::ai_activities::active_task_count(),
        toplevels().all().len(),
        workspaces().all().len(),
        tray().items().len(),
        crate::theme::is_dark(),
    )
}

/// The output where the window with the keyboard is, else the first.
pub fn focused_output() -> Option<String> {
    toplevels()
        .active()
        .and_then(|t| t.outputs.first().cloned())
        .or_else(|| outputs().first().map(|o| o.name.clone()))
}

fn run(line: &str) -> Result<String, String> {
    let trimmed = line.trim();
    if let Some(raw) = trimmed.strip_prefix("browser-download ") {
        crate::transfers::ingest_zen_download(raw)?;
        return Ok(String::new());
    }
    if let Some(raw) = trimmed.strip_prefix("browser-media ") {
        crate::now_playing::receive(raw)?;
        return Ok(String::new());
    }
    if trimmed == "browser-downloads-clear" {
        crate::transfers::clear_zen_downloads();
        return Ok(String::new());
    }
    if let Some(raw) = trimmed.strip_prefix("ai-event ") {
        crate::ai_activities::ingest_hook_json(raw)?;
        return Ok(String::new());
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    match words.as_slice() {
        ["toggle" | "open", "wallpaper" | "settings", rest @ ..] => {
            let output = rest
                .first()
                .map(|s| s.to_string())
                .or_else(focused_output)
                .ok_or("no output")?;
            if words[0] == "toggle" {
                crate::control_center::toggle_at(&output, crate::control_center::Page::Settings);
            } else {
                crate::control_center::open_at_output(
                    &output,
                    crate::control_center::Page::Settings,
                );
            }
            Ok(String::new())
        }
        ["toggle" | "open", "display", rest @ ..] => {
            let output = rest
                .first()
                .map(|s| s.to_string())
                .or_else(focused_output)
                .ok_or("no output")?;
            if words[0] == "toggle" {
                crate::control_center::toggle_at(&output, crate::control_center::Page::Display);
            } else {
                crate::control_center::open_at_output(
                    &output,
                    crate::control_center::Page::Display,
                );
            }
            Ok(String::new())
        }
        ["ai", "json", ..] => {
            let raw = line
                .trim()
                .strip_prefix("ai json")
                .map(str::trim)
                .ok_or("missing json payload")?;
            crate::ai_activities::ingest_ipc_json(raw)
        }
        ["ai", sub @ ..] => run_ai(sub),
        ["activity", "json", ..] => {
            let raw = line
                .trim()
                .strip_prefix("activity json")
                .map(str::trim)
                .ok_or("missing json payload")?;
            run_activity_json(raw)
        }
        ["activity", sub @ ..] => run_activity(sub),
        ["toggle" | "open", "media", rest @ ..] => {
            let output = rest
                .first()
                .map(|s| s.to_string())
                .or_else(focused_output)
                .ok_or("no output")?;
            crate::live_activities::toggle_player(&output).map(|()| String::new())
        }
        ["toggle" | "open", name, rest @ ..] => {
            let panel = Panel::from_name(name).ok_or_else(|| format!("no panel called {name}"))?;
            let output = rest
                .first()
                .map(|s| s.to_string())
                .or_else(focused_output)
                .ok_or("no output")?;
            let open_now = panels::current().is_some_and(|(o, p)| o == output && p == panel);
            if words[0] == "toggle" && open_now {
                panels::close();
            } else {
                panels::open(&output, panel);
            }
            Ok(String::new())
        }
        // There is no unlock: only the password does that.
        ["lock"] => {
            crate::lock::lock();
            Ok(String::new())
        }
        ["close"] => {
            panels::close();
            Ok(String::new())
        }
        ["theme", mode] => {
            let mode = match *mode {
                "dark" => ThemeMode::Dark,
                "light" => ThemeMode::Light,
                "auto" => ThemeMode::Auto,
                "toggle" if crate::theme::is_dark() => ThemeMode::Light,
                "toggle" => ThemeMode::Dark,
                other => return Err(format!("no theme called {other}")),
            };
            settings().update(|s| s.mode = mode);
            Ok(String::new())
        }
        ["status"] => Ok(status()),
        ["quit"] => {
            let _ = std::fs::remove_file(socket());
            quit();
            Ok(String::new())
        }
        _ => Err(format!("unknown command: {line}")),
    }
}

fn run_ai(args: &[&str]) -> Result<String, String> {
    match args {
        ["remove" | "rm", provider] => {
            crate::ai_activities::remove_provider(provider);
            Ok(String::new())
        }
        ["remove" | "rm", provider, task_id] => {
            crate::ai_activities::remove_task(provider, task_id);
            Ok(String::new())
        }
        ["clear"] => {
            crate::ai_activities::clear_all();
            Ok(String::new())
        }
        ["list"] => Ok(crate::ai_activities::list_json()),
        _ => Err("usage: ai json <JSON> | remove <provider> [task_id] | clear | list".into()),
    }
}

fn parse_hex_color(s: &str) -> Option<u32> {
    let hex = s.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

fn run_activity_json(raw: &str) -> Result<String, String> {
    let v: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid json: {e}"))?;
    let id = v
        .get("id")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or("missing string field 'id'")?
        .to_owned();
    let str_field = |k: &str| {
        v.get(k)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let progress = v
        .get("progress")
        .and_then(serde_json::Value::as_u64)
        .map(|n| n.min(100) as u8);
    let accent = v
        .get("accent")
        .and_then(serde_json::Value::as_str)
        .and_then(parse_hex_color);
    let icon = v
        .get("icon")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let priority = v
        .get("priority")
        .and_then(serde_json::Value::as_u64)
        .map(|n| n.min(100) as u8)
        .unwrap_or(crate::live_activities::PRIORITY_IPC_DEFAULT);
    let cmd = v
        .get("cmd")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let expires_at = v
        .get("ttl")
        .and_then(serde_json::Value::as_u64)
        .filter(|s| *s > 0)
        .map(|s| std::time::Instant::now() + std::time::Duration::from_secs(s));
    let mut title = str_field("title");
    if title.is_empty() {
        title = id.clone();
    }
    crate::live_activities::set_ipc(crate::live_activities::IpcActivity {
        id,
        title,
        trailing: str_field("trailing"),
        body: str_field("body"),
        progress,
        accent,
        icon,
        priority,
        cmd,
        expires_at,
        revision: 0,
    });
    Ok(String::new())
}

/// Parses `activity set <id> --flag multi word value ...`, tolerating `ipc::send`'s space joining.
fn run_activity(args: &[&str]) -> Result<String, String> {
    match args {
        ["remove" | "rm", id] => {
            if crate::live_activities::remove_ipc(id) {
                Ok(String::new())
            } else {
                Err(format!("activity '{id}' not found"))
            }
        }
        ["clear"] => {
            crate::live_activities::clear_ipc();
            Ok(String::new())
        }
        ["unhide"] => {
            crate::live_activities::unhide_all();
            Ok(String::new())
        }
        ["list"] => {
            let list: Vec<serde_json::Value> = crate::live_activities::list_ipc()
                .into_iter()
                .map(|a| {
                    serde_json::json!({
                        "id": a.id,
                        "title": a.title,
                        "trailing": a.trailing,
                        "progress": a.progress,
                        "priority": a.priority,
                    })
                })
                .collect();
            Ok(serde_json::to_string(&list).unwrap_or_else(|_| "[]".into()))
        }
        ["set", id, rest @ ..] => {
            let mut spec = crate::live_activities::IpcActivity {
                id: (*id).to_owned(),
                title: (*id).to_owned(),
                trailing: String::new(),
                body: String::new(),
                progress: None,
                accent: None,
                icon: None,
                priority: crate::live_activities::PRIORITY_IPC_DEFAULT,
                cmd: None,
                expires_at: None,
                revision: 0,
            };
            let mut i = 0;
            while i < rest.len() {
                let flag = rest[i];
                if !flag.starts_with("--") {
                    i += 1;
                    continue;
                }
                i += 1;
                let start = i;
                while i < rest.len() && !rest[i].starts_with("--") {
                    i += 1;
                }
                let val = rest[start..i].join(" ");
                match flag {
                    "--title" => spec.title = val,
                    "--trailing" => spec.trailing = val,
                    "--body" => spec.body = val,
                    "--progress" => {
                        let p: u8 = val
                            .trim_end_matches('%')
                            .parse()
                            .map_err(|_| format!("invalid progress: {val}"))?;
                        spec.progress = Some(p.min(100));
                    }
                    "--accent" => {
                        spec.accent = Some(
                            parse_hex_color(&val)
                                .ok_or_else(|| format!("invalid hex color: {val}"))?,
                        );
                    }
                    "--icon" => spec.icon = (!val.is_empty()).then_some(val),
                    "--priority" => {
                        let p: u8 = val
                            .parse()
                            .map_err(|_| format!("invalid priority: {val}"))?;
                        spec.priority = p.min(100);
                    }
                    "--ttl" => {
                        let secs: u64 = val
                            .parse()
                            .map_err(|_| format!("invalid ttl seconds: {val}"))?;
                        spec.expires_at = (secs > 0).then(|| {
                            std::time::Instant::now() + std::time::Duration::from_secs(secs)
                        });
                    }
                    "--cmd" => spec.cmd = (!val.is_empty()).then_some(val),
                    other => return Err(format!("unknown flag: {other}")),
                }
            }
            crate::live_activities::set_ipc(spec);
            Ok(String::new())
        }
        _ => Err("usage: activity set <id> [--flags...] | json <JSON> | remove <id> | clear | unhide | list".into()),
    }
}
