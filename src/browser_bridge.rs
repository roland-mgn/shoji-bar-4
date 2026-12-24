//! Browser tab switching and media-player window activation for `shoji-bar-4`.
//!
//! Combines three layers so clicking a media card's icon or title brings you straight to the
//! source:
//! 1. **Exact tab jump in Zen / Firefox** via a built-in native messaging host
//!    (`shoji-bar-4 browser-bridge`) speaking the `org.kde.plasma.browser_integration`
//!    `tabsrunner` protocol (`getTabs` + `activate`) over `$XDG_RUNTIME_DIR/shoji-browser-bridge.sock`.
//! 2. **MPRIS `Raise()`** for MPRIS-capable players.
//! 3. **Wayland toplevel activation** (`toplevels().all()`) so ShojiWM switches workspaces and
//!    raises the browser or player window immediately.

use crate::media_panel::{extract_youtube_video_id, normalize_media_title};
use crate::now_playing::is_placeholder;
use anti_webui::shell::{AudioStream, Player, Toplevel, toplevels};
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const MAX_NATIVE_MSG_BYTES: usize = 16 * 1024 * 1024;
const BRIDGE_TIMEOUT: Duration = Duration::from_millis(1500);

pub fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    dir.join("shoji-browser-bridge.sock")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiWebTab {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub active: bool,
    pub audible: bool,
}

fn is_ai_web_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("://chatgpt.com")
        || lower.contains("://chat.openai.com")
        || lower.contains("://claude.ai")
        || lower.contains("://gemini.google.com")
        || lower.contains("://aistudio.google.com")
}

fn is_interesting_ai_tab(tab: &BrowserTab) -> bool {
    if !is_ai_web_url(&tab.url) {
        return false;
    }
    if tab.audible {
        return true;
    }
    let t = tab.title.trim_start();
    t.starts_with('⏳') || t.starts_with('❓') || t.starts_with('✅') || t.starts_with('⚡')
}

fn fetch_tabs_from_browser(
    stdout: &Arc<Mutex<io::Stdout>>,
    tabs_state: &Arc<(Mutex<TabsState>, Condvar)>,
) -> Result<Vec<BrowserTab>, &'static str> {
    let start_rev = {
        let st = tabs_state.0.lock().unwrap();
        if st.closed {
            return Err("closed");
        }
        st.revision
    };

    let get_tabs = serde_json::json!({
        "subsystem": "tabsrunner",
        "action": "getTabs",
        "payload": {}
    });
    if send_to_browser(stdout, &get_tabs).is_err() {
        return Err("write_failed");
    }

    let deadline = Instant::now() + BRIDGE_TIMEOUT;
    let mut st = tabs_state.0.lock().unwrap();
    while st.revision == start_rev && !st.closed {
        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let (guard, timeout) = tabs_state.1.wait_timeout(st, rem).unwrap();
        st = guard;
        if timeout.timed_out() {
            break;
        }
    }
    if st.revision == start_rev {
        Err("timeout")
    } else {
        Ok(st.tabs.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BrowserTab {
    id: i64,
    title: String,
    url: String,
    active: bool,
    audible: bool,
    muted: bool,
}

#[derive(Default)]
struct TabsState {
    revision: u64,
    tabs: Vec<BrowserTab>,
    closed: bool,
}

/// Keeps what the page that plays last says of it. Gives what the shell is told when it changed.
fn follow_media(
    known: &mut Option<serde_json::Value>,
    event: &str,
    msg: &serde_json::Value,
) -> Option<serde_json::Value> {
    let text =
        |v: &serde_json::Value, k: &str| v.get(k).and_then(|v| v.as_str()).unwrap_or("").to_owned();
    let mut next = known.clone().unwrap_or_else(|| serde_json::json!({}));
    match event {
        "gone" => next = serde_json::Value::Null,
        "titlechange" => next["page_title"] = text(msg, "pageTitle").into(),
        "playing" | "metadata" => {
            let meta = msg.get("metadata").cloned().unwrap_or_default();
            for k in ["title", "artist", "album"] {
                next[k] = text(&meta, k).into();
            }
            next["art_url"] = biggest_artwork(&meta).into();
            if event == "playing" {
                let tab = text(msg, "tabTitle");
                let page = Some(text(msg, "pageTitle"))
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| tab.clone());
                // A player built into another page: its sound has the name of the player, and the
                // browser tells the system the name of the tab.
                let inside = normalize_media_title(&tab) != normalize_media_title(&page);
                next["tab_title"] = if inside { tab } else { String::new() }.into();
                next["page_title"] = page.into();
                next["url"] = text(msg, "url").into();
            }
        }
        _ => return None,
    }
    if known.as_ref().unwrap_or(&serde_json::Value::Null) == &next {
        return None;
    }
    *known = (!next.is_null()).then(|| next.clone());
    Some(next)
}

/// The address of the largest cover a page offers.
fn biggest_artwork(meta: &serde_json::Value) -> String {
    let side = |a: &serde_json::Value| {
        let sizes = a.get("sizes").and_then(|s| s.as_str()).unwrap_or("");
        sizes
            .split_whitespace()
            .filter_map(|s| s.to_lowercase().split_once('x')?.0.parse::<u32>().ok())
            .max()
            .unwrap_or(0)
    };
    meta.get("artwork")
        .and_then(|a| a.as_array())
        .into_iter()
        .flatten()
        .filter(|a| {
            a.get("src")
                .and_then(|s| s.as_str())
                .is_some_and(|s| s.starts_with("https://"))
        })
        .max_by_key(|a| side(a))
        .and_then(|a| a.get("src")?.as_str())
        .unwrap_or("")
        .to_owned()
}

fn read_native_msg(r: &mut impl Read) -> io::Result<Option<serde_json::Value>> {
    let mut len_buf = [0u8; 4];
    match r.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_ne_bytes(len_buf) as usize;
    if len == 0 || len > MAX_NATIVE_MSG_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid native message length: {len}"),
        ));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    let val =
        serde_json::from_slice(&body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Some(val))
}

fn write_native_msg(w: &mut impl Write, val: &serde_json::Value) -> io::Result<()> {
    let body =
        serde_json::to_vec(val).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if body.len() > MAX_NATIVE_MSG_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "outgoing native message too large",
        ));
    }
    let len = (body.len() as u32).to_ne_bytes();
    w.write_all(&len)?;
    w.write_all(&body)?;
    w.flush()
}

fn parse_tabs_array(val: &serde_json::Value) -> Vec<BrowserTab> {
    let Some(arr) = val.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|t| {
            let id = t.get("id")?.as_i64()?;
            let title = t
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let url = t
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let active = t.get("active").and_then(|v| v.as_bool()).unwrap_or(false);
            let audible = t.get("audible").and_then(|v| v.as_bool()).unwrap_or(false);
            let muted = t
                .get("mutedInfo")
                .and_then(|m| m.get("muted"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            Some(BrowserTab {
                id,
                title,
                url,
                active,
                audible,
                muted,
            })
        })
        .collect()
}

fn strip_url_fragment(u: &str) -> &str {
    u.split('#').next().unwrap_or(u).trim()
}

fn pick_matching_tab<'a>(
    tabs: &'a [BrowserTab],
    query_title: &str,
    query_url: Option<&str>,
) -> Option<&'a BrowserTab> {
    let q_norm = normalize_media_title(query_title);
    let q_url = query_url.map(strip_url_fragment).filter(|u| !u.is_empty());
    let q_yt = q_url.and_then(extract_youtube_video_id);

    let mut best: Option<(i32, &BrowserTab)> = None;
    for tab in tabs {
        let mut score = 0i32;

        if let Some(ref vid) = q_yt
            && extract_youtube_video_id(&tab.url).as_deref() == Some(vid.as_str())
        {
            score = score.max(1000);
        }

        if let Some(u) = q_url
            && strip_url_fragment(&tab.url) == u
        {
            score = score.max(950);
        }

        let t_norm = normalize_media_title(&tab.title);
        if !q_norm.is_empty() && !t_norm.is_empty() {
            if t_norm == q_norm {
                score = score.max(800);
            } else if q_norm.chars().count() >= 4
                // "YouTube Music" is part of every song's tab, so it says nothing about which.
                && !is_placeholder(query_title)
                && !is_placeholder(&tab.title)
            {
                if t_norm.starts_with(&q_norm) || q_norm.starts_with(&t_norm) {
                    score = score.max(600);
                } else if t_norm.contains(&q_norm) || q_norm.contains(&t_norm) {
                    score = score.max(450);
                }
            }
        }

        if score == 0 {
            continue;
        }
        if tab.audible {
            score += 40;
        }
        if !tab.muted {
            score += 15;
        }
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, tab));
        }
    }
    best.map(|(_, tab)| tab)
}

fn send_to_browser(stdout: &Mutex<io::Stdout>, msg: &serde_json::Value) -> io::Result<()> {
    let mut out = stdout.lock().unwrap();
    write_native_msg(&mut *out, msg)
}

/// Merges a Plasma Integration `downloads` event (`created` or `update`) into `cache`,
/// returning the merged download object and whether it reached a terminal state.
///
/// Firefox/Zen emits two deltas on cancel (`downloadsCmd_cancel`):
/// 1. `{ id, state: "interrupted", paused: true, canResume: true }`
/// 2. `{ id, paused: false, canResume: false, error: "USER_CANCELED" }` (no `state` field)
/// Keeping resumable paused interruptions in `cache` prevents Delta #2 from losing `state` and
/// resurrecting the cancelled download as `"in_progress"`, and `terminal_ids` drops late trailing
/// deltas (e.g. `exists: false` or `endTime`).
fn merge_download_event(
    cache: &mut HashMap<i64, serde_json::Value>,
    terminal_ids: &mut HashSet<i64>,
    event: &str,
    val: &serde_json::Value,
) -> Option<(serde_json::Value, bool)> {
    let obj = val.as_object()?;
    let id = obj.get("id")?.as_i64()?;
    let incoming_state = obj.get("state").and_then(|v| v.as_str());

    if event == "created" || incoming_state == Some("in_progress") {
        terminal_ids.remove(&id);
    } else if terminal_ids.contains(&id) {
        return None;
    }

    let mut synthetic_interrupted = false;
    if !cache.contains_key(&id) && incoming_state.is_none() {
        let has_error = obj
            .get("error")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.is_empty());
        let stopped_unresumable = obj.get("paused").and_then(|v| v.as_bool()) == Some(false)
            && obj.get("canResume").and_then(|v| v.as_bool()) == Some(false);
        if has_error || stopped_unresumable {
            synthetic_interrupted = true;
        } else {
            return None;
        }
    }

    let entry = cache
        .entry(id)
        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
    if let Some(target) = entry.as_object_mut() {
        if synthetic_interrupted {
            target.insert(
                "state".into(),
                serde_json::Value::String("interrupted".into()),
            );
        }
        for (k, v) in obj {
            // Preserve previously known totalBytes/filename when partial updates emit empty/negative values.
            if k == "totalBytes"
                && v.as_i64().is_some_and(|n| n < 0)
                && target
                    .get("totalBytes")
                    .and_then(|x| x.as_i64())
                    .is_some_and(|n| n > 0)
            {
                continue;
            }
            if k == "filename"
                && v.as_str().is_some_and(|s| s.is_empty())
                && target
                    .get("filename")
                    .and_then(|x| x.as_str())
                    .is_some_and(|s| !s.is_empty())
            {
                continue;
            }
            target.insert(k.clone(), v.clone());
        }
        if incoming_state == Some("in_progress")
            && obj.get("error").is_none_or(serde_json::Value::is_null)
        {
            target.remove("error");
        }
    }

    let state = entry
        .get("state")
        .and_then(|v| v.as_str())
        .unwrap_or("in_progress");
    let paused = entry
        .get("paused")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let can_resume = entry
        .get("canResume")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let terminal = state == "complete" || (state == "interrupted" && !(paused && can_resume));
    let merged = entry.clone();
    if terminal {
        cache.remove(&id);
        terminal_ids.insert(id);
    }
    Some((merged, terminal))
}

fn send_to_shell_ipc(line: &str) {
    let mut candidates = vec![crate::ipc::socket()];
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let name = entry.file_name();
            let s = name.to_string_lossy();
            if s.starts_with("shoji-bar-4.") && s.ends_with(".sock") {
                let p = entry.path();
                if !candidates.contains(&p) {
                    candidates.push(p);
                }
            }
        }
    }
    for sock in candidates {
        if let Ok(mut stream) = UnixStream::connect(&sock) {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
            if writeln!(stream, "{line}").is_ok() {
                let _ = stream.flush();
                let mut reply = String::new();
                let _ = BufReader::new(stream).read_line(&mut reply);
                return;
            }
        }
    }
}

fn handle_socket_client(
    mut stream: UnixStream,
    stdout: &Arc<Mutex<io::Stdout>>,
    tabs_state: &Arc<(Mutex<TabsState>, Condvar)>,
    downloads_cache: &Arc<Mutex<HashMap<i64, serde_json::Value>>>,
    media_cache: &Arc<Mutex<Option<serde_json::Value>>>,
    push_tx: &Sender<String>,
) {
    let _ = stream.set_read_timeout(Some(BRIDGE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(BRIDGE_TIMEOUT));

    let mut line = String::new();
    {
        let mut reader = BufReader::new(&stream);
        if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
            return;
        }
    }
    let Ok(req) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
        let _ = writeln!(stream, r#"{{"ok":false,"reason":"bad_json"}}"#);
        return;
    };

    match req.get("action").and_then(|v| v.as_str()) {
        Some("ping") => {
            let _ = writeln!(stream, r#"{{"ok":true}}"#);
        }
        Some("activate_tab") => {
            let title = req
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let url = req.get("url").and_then(|v| v.as_str()).map(str::to_owned);

            let tabs = match fetch_tabs_from_browser(stdout, tabs_state) {
                Ok(tabs) => tabs,
                Err(reason) => {
                    let _ = writeln!(stream, r#"{{"ok":false,"reason":"{reason}"}}"#);
                    return;
                }
            };

            if let Some(tab) = pick_matching_tab(&tabs, &title, url.as_deref()) {
                let activate = serde_json::json!({
                    "subsystem": "tabsrunner",
                    "action": "activate",
                    "payload": { "tabId": tab.id }
                });
                if send_to_browser(stdout, &activate).is_ok() {
                    let reply = serde_json::json!({
                        "ok": true,
                        "tabId": tab.id,
                        "title": tab.title,
                    });
                    let _ = writeln!(stream, "{reply}");
                } else {
                    let _ = writeln!(stream, r#"{{"ok":false,"reason":"activate_failed"}}"#);
                }
            } else {
                let _ = writeln!(stream, r#"{{"ok":false,"reason":"not_found"}}"#);
            }
        }
        Some("list_ai_tabs") => {
            let tabs = match fetch_tabs_from_browser(stdout, tabs_state) {
                Ok(tabs) => tabs,
                Err(reason) => {
                    let _ = writeln!(stream, r#"{{"ok":false,"reason":"{reason}"}}"#);
                    return;
                }
            };
            let matched: Vec<serde_json::Value> = tabs
                .into_iter()
                .filter(is_interesting_ai_tab)
                .map(|t| {
                    serde_json::json!({
                        "id": t.id,
                        "title": t.title,
                        "url": t.url,
                        "active": t.active,
                        "audible": t.audible,
                    })
                })
                .collect();
            let reply = serde_json::json!({ "ok": true, "tabs": matched });
            let _ = writeln!(stream, "{reply}");
        }
        Some("sync_media") => {
            if let Some(m) = media_cache.lock().unwrap().as_ref() {
                let _ = push_tx.send(format!("browser-media {m}"));
            }
            let _ = writeln!(stream, r#"{{"ok":true}}"#);
        }
        Some("sync_downloads") => {
            let cached: Vec<serde_json::Value> = {
                let map = downloads_cache.lock().unwrap();
                map.values().cloned().collect()
            };
            for dl in cached {
                let payload = serde_json::json!({ "event": "update", "download": dl });
                let _ = push_tx.send(format!("browser-download {payload}"));
            }
            let create_all = serde_json::json!({
                "subsystem": "downloads",
                "action": "createAll",
                "payload": {}
            });
            let _ = send_to_browser(stdout, &create_all);
            let _ = writeln!(stream, r#"{{"ok":true}}"#);
        }
        Some("download_control") => {
            let op = req.get("op").and_then(|v| v.as_str()).unwrap_or("");
            let id = req.get("downloadId").and_then(|v| v.as_i64());
            if let (true, Some(download_id)) = (matches!(op, "suspend" | "resume" | "cancel"), id) {
                let msg = serde_json::json!({
                    "subsystem": "downloads",
                    "action": op,
                    "payload": { "downloadId": download_id }
                });
                if send_to_browser(stdout, &msg).is_ok() {
                    if op == "cancel" {
                        let missing = !downloads_cache.lock().unwrap().contains_key(&download_id);
                        if missing {
                            let synthetic = serde_json::json!({
                                "event": "update",
                                "download": {
                                    "id": download_id,
                                    "state": "interrupted",
                                    "paused": false,
                                    "canResume": false,
                                    "error": "USER_CANCELED"
                                }
                            });
                            let _ = push_tx.send(format!("browser-download {synthetic}"));
                        }
                    }
                    let _ = writeln!(stream, r#"{{"ok":true}}"#);
                } else {
                    let _ = writeln!(stream, r#"{{"ok":false,"reason":"write_failed"}}"#);
                }
            } else {
                let _ = writeln!(stream, r#"{{"ok":false,"reason":"bad_args"}}"#);
            }
        }
        _ => {
            let _ = writeln!(stream, r#"{{"ok":false,"reason":"unknown_action"}}"#);
        }
    }
}

/// Entrypoint for `shoji-bar-4 browser-bridge` spawned by Zen/Firefox as a stdio native
/// messaging host for `org.kde.plasma.browser_integration`.
pub fn run_host() -> i32 {
    let stdout = Arc::new(Mutex::new(io::stdout()));
    let tabs_state = Arc::new((Mutex::new(TabsState::default()), Condvar::new()));
    let downloads_cache = Arc::new(Mutex::new(HashMap::<i64, serde_json::Value>::new()));
    let terminal_ids = Arc::new(Mutex::new(HashSet::<i64>::new()));
    let media_cache = Arc::new(Mutex::new(None::<serde_json::Value>));
    let (push_tx, push_rx) = mpsc::channel::<String>();
    std::thread::Builder::new()
        .name("browser-bridge-push".into())
        .spawn(move || {
            for line in push_rx {
                send_to_shell_ipc(&line);
            }
        })
        .ok();

    // First valid message sets `receivedMessageOnce = true` in Plasma Integration so the icon
    // clears its startup-error badge and auto-reconnects on transient disconnects.
    let hello = serde_json::json!({
        "subsystem": "debug",
        "action": "debug",
        "payload": {
            "message": "shoji-bar-4 browser-bridge ready",
            "severity": "info"
        }
    });
    if send_to_browser(&stdout, &hello).is_err() {
        return 1;
    }
    let create_all = serde_json::json!({
        "subsystem": "downloads",
        "action": "createAll",
        "payload": {}
    });
    let _ = send_to_browser(&stdout, &create_all);

    let path = socket_path();
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("shoji-bar-4 browser-bridge: bind {}: {e}", path.display());
            return 1;
        }
    };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    let our_ino = std::fs::metadata(&path).ok().map(|m| m.ino());

    let sock_stdout = stdout.clone();
    let sock_tabs = tabs_state.clone();
    let sock_downloads = downloads_cache.clone();
    let sock_media = media_cache.clone();
    let sock_push = push_tx.clone();
    std::thread::Builder::new()
        .name("browser-bridge-sock".into())
        .spawn(move || {
            for conn in listener.incoming() {
                match conn {
                    Ok(stream) => {
                        let out = sock_stdout.clone();
                        let tabs = sock_tabs.clone();
                        let cache = sock_downloads.clone();
                        let media = sock_media.clone();
                        let tx = sock_push.clone();
                        std::thread::spawn(move || {
                            handle_socket_client(stream, &out, &tabs, &cache, &media, &tx)
                        });
                    }
                    Err(_) => break,
                }
            }
        })
        .ok();

    let mut stdin = io::stdin().lock();
    while let Ok(Some(msg)) = read_native_msg(&mut stdin) {
        let subsystem = msg.get("subsystem").and_then(|v| v.as_str()).unwrap_or("");
        let event = msg.get("event").and_then(|v| v.as_str()).unwrap_or("");

        if subsystem == "tabsrunner" && event == "gotTabs" {
            let tabs = msg.get("tabs").map(parse_tabs_array).unwrap_or_default();
            let mut st = tabs_state.0.lock().unwrap();
            st.tabs = tabs;
            st.revision = st.revision.wrapping_add(1);
            tabs_state.1.notify_all();
        } else if subsystem == "mpris" && msg.get("serial").is_none() {
            // Only in memory, and only to the shell.
            let news = follow_media(&mut media_cache.lock().unwrap(), event, &msg);
            if let Some(news) = news {
                let _ = push_tx.send(format!("browser-media {news}"));
            }
        } else if subsystem == "downloads" && matches!(event, "created" | "update") {
            if let Some(dl) = msg.get("download") {
                let merged = {
                    let mut cache = downloads_cache.lock().unwrap();
                    let mut term = terminal_ids.lock().unwrap();
                    merge_download_event(&mut cache, &mut term, event, dl)
                };
                if let Some((merged_dl, _)) = merged {
                    let payload = serde_json::json!({ "event": event, "download": merged_dl });
                    let _ = push_tx.send(format!("browser-download {payload}"));
                }
            }
        } else if let Some(serial) = msg.get("serial").and_then(|v| v.as_i64()) {
            let payload = match (subsystem, event) {
                ("settings", "getVersion") => serde_json::json!({ "host": 1, "extension": 1 }),
                ("settings", "getSubsystemStatus") => serde_json::json!({
                    "tabsrunner": { "loaded": true },
                    "mpris": { "loaded": true },
                    "downloads": { "loaded": true }
                }),
                _ => serde_json::json!({}),
            };
            let reply = serde_json::json!({
                "replyToSerial": serial,
                "payload": payload,
            });
            let _ = send_to_browser(&stdout, &reply);
        }
    }

    drop(push_tx);
    send_to_shell_ipc("browser-downloads-clear");
    send_to_shell_ipc("browser-media null");

    {
        let mut st = tabs_state.0.lock().unwrap();
        st.closed = true;
        tabs_state.1.notify_all();
    }
    if let Some(ino) = our_ino
        && std::fs::metadata(&path).ok().map(|m| m.ino()) == Some(ino)
    {
        let _ = std::fs::remove_file(&path);
    }
    0
}

fn send_bridge_request_async(req: serde_json::Value) {
    std::thread::Builder::new()
        .name("browser-bridge-req".into())
        .spawn(move || {
            let Ok(mut stream) = UnixStream::connect(socket_path()) else {
                return;
            };
            let _ = stream.set_read_timeout(Some(BRIDGE_TIMEOUT));
            let _ = stream.set_write_timeout(Some(BRIDGE_TIMEOUT));
            if writeln!(stream, "{req}").is_err() {
                return;
            }
            let _ = stream.flush();
            let mut reply = String::new();
            let _ = BufReader::new(stream).read_line(&mut reply);
        })
        .ok();
}

fn send_activate_tab_async(title: String, url: Option<String>) {
    send_bridge_request_async(serde_json::json!({
        "action": "activate_tab",
        "title": title,
        "url": url,
    }));
}

/// Sends a download control action (`"suspend"`, `"resume"`, or `"cancel"`) to Zen/Firefox.
pub fn control_download(op: &'static str, download_id: i64) {
    send_bridge_request_async(serde_json::json!({
        "action": "download_control",
        "op": op,
        "downloadId": download_id,
    }));
}

/// Requests the running Zen/Firefox bridge to replay active downloads (e.g. after shell restart).
pub fn request_sync_downloads() {
    send_bridge_request_async(serde_json::json!({ "action": "sync_downloads" }));
}

/// Asks the bridge to tell again what plays, for a shell that has just started.
pub fn request_sync_media() {
    send_bridge_request_async(serde_json::json!({ "action": "sync_media" }));
}

/// Switches to a matching browser tab (via native bridge) and raises the browser window.
pub fn activate_tab_by_url_or_title(title: &str, url: Option<&str>) {
    send_activate_tab_async(title.to_owned(), url.map(str::to_owned));
    activate_matching_toplevel("zen", None, title);
}

/// Synchronously queries Zen/Firefox for active AI web tabs (`chatgpt.com`, `claude.ai`,
/// `gemini.google.com`, `aistudio.google.com`) signaling working/waiting/done or audible state.
pub fn query_ai_tabs() -> Vec<AiWebTab> {
    let Ok(mut stream) = UnixStream::connect(socket_path()) else {
        return Vec::new();
    };
    let _ = stream.set_read_timeout(Some(BRIDGE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(BRIDGE_TIMEOUT));
    if writeln!(stream, r#"{{"action":"list_ai_tabs"}}"#).is_err() {
        return Vec::new();
    }
    let _ = stream.flush();
    let mut reply = String::new();
    if BufReader::new(stream).read_line(&mut reply).is_err() {
        return Vec::new();
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(reply.trim()) else {
        return Vec::new();
    };
    let Some(arr) = val.get("tabs").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|t| {
            Some(AiWebTab {
                id: t.get("id")?.as_i64()?,
                title: t
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned(),
                url: t
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned(),
                active: t.get("active").and_then(|v| v.as_bool()).unwrap_or(false),
                audible: t.get("audible").and_then(|v| v.as_bool()).unwrap_or(false),
            })
        })
        .collect()
}

/// Raises/activates the best matching Wayland window for `app_hint` (e.g. `"steam"`).
pub fn activate_window_by_app(app_hint: &str) {
    activate_matching_toplevel(app_hint, None, "");
}

/// Checks whether a live Zen/Firefox native messaging bridge is currently connected.
#[allow(dead_code)]
pub fn is_connected() -> bool {
    let Ok(mut stream) = UnixStream::connect(socket_path()) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    if writeln!(stream, r#"{{"action":"ping"}}"#).is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).is_ok() && reply.contains(r#""ok":true"#)
}

#[derive(Clone, Debug)]
struct ToplevelCandidate {
    idx: usize,
    app_id: String,
    title: String,
    minimized: bool,
    activated: bool,
}

fn app_matches_toplevel(app_hint: &str, mpris_name: Option<&str>, app_id: &str) -> bool {
    let id = app_id.trim().to_ascii_lowercase();
    if id.is_empty() {
        return false;
    }
    let hint = app_hint.trim().to_ascii_lowercase();
    let mpris = mpris_name.unwrap_or("").trim().to_ascii_lowercase();

    if !hint.is_empty() && (id == hint || id.contains(&hint) || hint.contains(&id)) {
        return true;
    }
    // Strip reverse-DNS prefixes like `org.mpris.MediaPlayer2.` / `app.zen_browser.zen`.
    let mpris_short = mpris
        .strip_prefix("org.mpris.mediaplayer2.")
        .unwrap_or(&mpris)
        .split('.')
        .next()
        .unwrap_or("");
    if !mpris_short.is_empty() && (id == mpris_short || id.contains(mpris_short)) {
        return true;
    }
    let is_gecko_source = hint.contains("zen")
        || hint.contains("firefox")
        || mpris_short == "firefox"
        || mpris_short == "zen";
    if is_gecko_source && (id == "zen" || id.contains("zen") || id.contains("firefox")) {
        return true;
    }
    false
}

fn pick_matching_toplevel_index(
    windows: &[ToplevelCandidate],
    app_hint: &str,
    mpris_name: Option<&str>,
    media_title: &str,
) -> Option<usize> {
    let q_norm = normalize_media_title(media_title);
    let mut best: Option<(i32, usize)> = None;

    for w in windows {
        let mut score = 0i32;
        if app_matches_toplevel(app_hint, mpris_name, &w.app_id) {
            score += 500;
        }
        let w_norm = normalize_media_title(&w.title);
        if !q_norm.is_empty() && !w_norm.is_empty() {
            if w_norm == q_norm {
                score += 400;
            } else if w_norm.contains(&q_norm) || q_norm.contains(&w_norm) {
                score += 250;
            }
        }
        if score == 0 {
            continue;
        }
        if !w.minimized {
            score += 20;
        }
        if !w.activated {
            score += 5;
        }
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, w.idx));
        }
    }
    best.map(|(_, idx)| idx)
}

fn activate_matching_toplevel(app_hint: &str, mpris_name: Option<&str>, media_title: &str) {
    let all: Vec<Toplevel> = toplevels().all();
    let candidates: Vec<ToplevelCandidate> = all
        .iter()
        .enumerate()
        .map(|(idx, t)| ToplevelCandidate {
            idx,
            app_id: t.app_id.clone(),
            title: t.title.clone(),
            minimized: t.minimized,
            activated: t.activated,
        })
        .collect();
    if let Some(idx) = pick_matching_toplevel_index(&candidates, app_hint, mpris_name, media_title)
        && let Some(win) = all.get(idx)
    {
        if win.minimized {
            drop(win.set_minimized(false));
        }
        drop(win.activate());
    }
}

fn is_browser_source(app_hint: &str, mpris_name: Option<&str>) -> bool {
    let hint = app_hint.trim().to_ascii_lowercase();
    let mpris = mpris_name.unwrap_or("").trim().to_ascii_lowercase();
    [
        "zen",
        "firefox",
        "librewolf",
        "floorp",
        "waterfox",
        "chromium",
        "chrome",
        "brave",
        "vivaldi",
        "opera",
        "edge",
    ]
    .iter()
    .any(|b| hint.contains(b) || mpris.contains(b))
}

/// Switches to the browser tab (via native bridge) and raises/activates the player window.
pub fn focus_media_player(p: &Player) {
    let (title, url) = crate::now_playing::tab(p);
    let url =
        url.or_else(|| crate::media_panel::art_query_for_title(&title).and_then(|q| q.page_url));
    if is_browser_source(&p.identity, Some(&p.name)) {
        send_activate_tab_async(title.clone(), url);
    }
    drop(p.raise());
    activate_matching_toplevel(&p.identity, Some(&p.name), &title);
}

/// Switches to the browser tab owning a secondary PipeWire audio stream and focuses its window.
pub fn focus_media_stream(s: &AudioStream) {
    let url = crate::media_panel::art_query_for_title(&s.media_name).and_then(|q| q.page_url);
    if is_browser_source(&s.app_name, None) {
        send_activate_tab_async(s.media_name.clone(), url);
    }
    activate_matching_toplevel(&s.app_name, None, &s.media_name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_built_into_a_page_keeps_both_names() {
        let told = |page: &str, tab: &str| {
            let msg = serde_json::json!({
                "metadata": { "title": "Song A" }, "url": "http://localhost:8917/",
                "pageTitle": page, "tabTitle": tab,
            });
            let told = follow_media(&mut None, "playing", &msg).unwrap();
            [&told["page_title"], &told["tab_title"]].map(|t| t.as_str().unwrap().to_owned())
        };
        assert_eq!(
            told("Song A - YouTube", "Player lab"),
            ["Song A - YouTube", "Player lab"]
        );
        // The same page, one of them with its counter.
        assert_eq!(
            told("Song A - YouTube", "(2) Song A - YouTube"),
            ["Song A - YouTube", ""]
        );
        assert_eq!(told("", "Song A - YouTube"), ["Song A - YouTube", ""]);
    }

    #[test]
    fn a_page_tells_what_it_plays() {
        let mut known = None;
        let mut hear = |event: &str, msg: serde_json::Value| follow_media(&mut known, event, &msg);
        let song = |title: &str| {
            serde_json::json!({
                "title": title, "artist": "Someone",
                "artwork": [
                    { "src": "https://lh3.example/60", "sizes": "60x60" },
                    { "src": "https://lh3.example/544", "sizes": "544x544" },
                    { "src": "data:image/png;base64,AAAA", "sizes": "900x900" },
                ],
            })
        };
        let home = "https://music.youtube.com/";
        let playing = serde_json::json!({
            "metadata": song("Song A"), "pageTitle": "YouTube Music", "url": home,
        });
        let told = hear("playing", playing.clone()).unwrap();
        assert_eq!(told["title"], "Song A");
        assert_eq!(told["artist"], "Someone");
        assert_eq!(told["art_url"], "https://lh3.example/544");
        assert_eq!(
            (&told["page_title"], &told["url"]),
            (&"YouTube Music".into(), &home.into())
        );
        // Nothing new, nothing said; and the clock of the song says nothing.
        assert_eq!(hear("playing", playing), None);
        assert_eq!(
            hear("timeupdate", serde_json::json!({ "currentTime": 3.0 })),
            None
        );

        let told = hear(
            "metadata",
            serde_json::json!({ "metadata": song("Song B") }),
        )
        .unwrap();
        assert_eq!(
            (&told["title"], &told["url"]),
            (&"Song B".into(), &home.into())
        );
        let renamed = serde_json::json!({ "pageTitle": "Song B | YouTube Music" });
        assert_eq!(
            hear("titlechange", renamed).unwrap()["page_title"],
            "Song B | YouTube Music"
        );
        assert_eq!(
            hear("gone", serde_json::json!({})),
            Some(serde_json::Value::Null)
        );
        assert_eq!(hear("gone", serde_json::json!({})), None);
    }

    #[test]
    fn a_tab_without_a_name_is_not_mistaken_for_another() {
        let tab = |id, title: &str, url: &str| BrowserTab {
            id,
            title: title.into(),
            url: url.into(),
            active: false,
            audible: false,
            muted: false,
        };
        let tabs = [
            tab(
                1,
                "Old song | YouTube Music",
                "https://music.youtube.com/watch?v=aaaaaaaaaaa",
            ),
            tab(2, "YouTube Music", "https://music.youtube.com/"),
        ];
        let home = Some("https://music.youtube.com/");
        let found = |title: &str, url| pick_matching_tab(&tabs, title, url).map(|t| t.id);
        assert_eq!(found("YouTube Music", home), Some(2));
        assert_eq!(found("YouTube Music", None), Some(2));
        assert_eq!(found("Old song", None), Some(1));
    }

    #[test]
    fn native_message_framing_round_trips_and_handles_eof() {
        let mut buf = Vec::new();
        let msg =
            serde_json::json!({"subsystem": "tabsrunner", "action": "getTabs", "payload": {}});
        write_native_msg(&mut buf, &msg).unwrap();
        let mut cursor = io::Cursor::new(buf);
        assert_eq!(read_native_msg(&mut cursor).unwrap(), Some(msg));
        assert_eq!(read_native_msg(&mut cursor).unwrap(), None);
    }

    #[test]
    fn picks_exact_youtube_url_or_title_tab_over_other_tabs() {
        let tabs = vec![
            BrowserTab {
                id: 1,
                title: "GitHub - ShojiWM".into(),
                url: "https://github.com/example/shojiwm".into(),
                active: true,
                audible: false,
                muted: false,
            },
            BrowserTab {
                id: 2,
                title: "EYE/花たん(cover) | YouTube Music".into(),
                url: "https://music.youtube.com/watch?v=ekrOL5c9cuQ&list=RDAMVM".into(),
                active: false,
                audible: true,
                muted: false,
            },
            BrowserTab {
                id: 3,
                title: "(1638) SteamOS Is Free Now… - YouTube".into(),
                url: "https://www.youtube.com/watch?v=7EIk0crvc0k".into(),
                active: false,
                audible: true,
                muted: false,
            },
        ];

        // Exact video ID match wins even if title differs.
        assert_eq!(
            pick_matching_tab(
                &tabs,
                "Old Title",
                Some("https://music.youtube.com/watch?v=ekrOL5c9cuQ")
            )
            .map(|t| t.id),
            Some(2)
        );

        // Normalized title match ignores YouTube unread counter (1637) vs (1638).
        assert_eq!(
            pick_matching_tab(&tabs, "(1637) SteamOS Is Free Now… - YouTube", None).map(|t| t.id),
            Some(3)
        );

        // Unrelated query returns None instead of jumping to a random tab.
        assert_eq!(pick_matching_tab(&tabs, "Completely Unrelated", None), None);
    }

    #[test]
    fn matches_zen_and_generic_app_toplevels() {
        let windows = vec![
            ToplevelCandidate {
                idx: 0,
                app_id: "Alacritty".into(),
                title: "zsh".into(),
                minimized: false,
                activated: true,
            },
            ToplevelCandidate {
                idx: 1,
                app_id: "zen".into(),
                title: "EYE/花たん(cover) | YouTube Music — Zen Browser".into(),
                minimized: false,
                activated: false,
            },
            ToplevelCandidate {
                idx: 2,
                app_id: "zen".into(),
                title: "Docs — Zen Browser".into(),
                minimized: false,
                activated: false,
            },
        ];

        assert_eq!(
            pick_matching_toplevel_index(
                &windows,
                "Mozilla zen",
                Some("org.mpris.MediaPlayer2.firefox.instance_1_244"),
                "EYE/花たん(cover) | YouTube Music"
            ),
            Some(1)
        );
        assert_eq!(
            pick_matching_toplevel_index(&windows, "Zen", None, "SteamOS - YouTube"),
            Some(1)
        );
    }

    #[test]
    fn merges_download_deltas_and_prunes_on_complete() {
        let mut cache = HashMap::new();
        let mut term = HashSet::new();
        let created = serde_json::json!({
            "id": 42,
            "filename": "/home/user/Downloads/distro.iso",
            "url": "https://example.com/distro.iso",
            "bytesReceived": 0,
            "totalBytes": -1,
            "state": "in_progress",
            "paused": false
        });
        let (m1, done1) = merge_download_event(&mut cache, &mut term, "created", &created).unwrap();
        assert!(!done1);
        assert_eq!(m1["totalBytes"], -1);

        let update1 = serde_json::json!({
            "id": 42,
            "bytesReceived": 500,
            "totalBytes": 1000
        });
        let (m2, done2) = merge_download_event(&mut cache, &mut term, "update", &update1).unwrap();
        assert!(!done2);
        assert_eq!(m2["filename"], "/home/user/Downloads/distro.iso");
        assert_eq!(m2["bytesReceived"], 500);
        assert_eq!(m2["totalBytes"], 1000);

        // Partial update with empty filename or -1 totalBytes keeps previous good values.
        let update2 = serde_json::json!({
            "id": 42,
            "filename": "",
            "totalBytes": -1,
            "bytesReceived": 1000,
            "state": "complete"
        });
        let (m3, done3) = merge_download_event(&mut cache, &mut term, "update", &update2).unwrap();
        assert!(done3);
        assert_eq!(m3["filename"], "/home/user/Downloads/distro.iso");
        assert_eq!(m3["totalBytes"], 1000);
        assert!(cache.is_empty());
    }

    #[test]
    fn zen_two_delta_cancel_does_not_resurrect_download() {
        let mut cache = HashMap::new();
        let mut term = HashSet::new();
        let created = serde_json::json!({
            "id": 9,
            "filename": "/home/user/Downloads/big.zip",
            "bytesReceived": 100,
            "totalBytes": 1000,
            "state": "in_progress",
            "paused": false,
            "canResume": false
        });
        let (_, done0) = merge_download_event(&mut cache, &mut term, "created", &created).unwrap();
        assert!(!done0);

        // Delta #1 from Zen downloadsCmd_cancel(): interrupted + paused + canResume, no error yet.
        let d1 = serde_json::json!({
            "id": 9,
            "state": "interrupted",
            "paused": true,
            "canResume": true
        });
        let (m1, done1) = merge_download_event(&mut cache, &mut term, "update", &d1).unwrap();
        assert!(!done1);
        assert_eq!(m1["state"], "interrupted");
        assert!(cache.contains_key(&9));

        // Delta #2 from removePartialData(): NO state field, paused=false, canResume=false, error=USER_CANCELED.
        let d2 = serde_json::json!({
            "id": 9,
            "paused": false,
            "canResume": false,
            "error": "USER_CANCELED",
            "endTime": "2026-12-22T00:00:00.000Z"
        });
        let (m2, done2) = merge_download_event(&mut cache, &mut term, "update", &d2).unwrap();
        assert!(done2);
        assert_eq!(m2["state"], "interrupted");
        assert_eq!(m2["paused"], false);
        assert_eq!(m2["error"], "USER_CANCELED");
        assert!(cache.is_empty());

        // Delta #3 trailing exists:false update must be ignored.
        let d3 = serde_json::json!({ "id": 9, "exists": false });
        assert!(merge_download_event(&mut cache, &mut term, "update", &d3).is_none());
        assert!(cache.is_empty());
    }

    #[test]
    fn zen_pause_and_resume_preserves_state() {
        let mut cache = HashMap::new();
        let mut term = HashSet::new();
        let created = serde_json::json!({
            "id": 12,
            "filename": "/home/user/Downloads/file.bin",
            "state": "in_progress",
            "paused": false,
            "canResume": false
        });
        merge_download_event(&mut cache, &mut term, "created", &created).unwrap();

        let p1 = serde_json::json!({
            "id": 12,
            "state": "interrupted",
            "paused": true,
            "canResume": true
        });
        let (_, done1) = merge_download_event(&mut cache, &mut term, "update", &p1).unwrap();
        assert!(!done1);

        let p2 = serde_json::json!({
            "id": 12,
            "error": "USER_CANCELED"
        });
        let (m2, done2) = merge_download_event(&mut cache, &mut term, "update", &p2).unwrap();
        assert!(!done2);
        assert_eq!(m2["paused"], true);
        assert_eq!(m2["canResume"], true);
        assert!(cache.contains_key(&12));

        // Cancelling the paused download marks it terminal and clears cache.
        let cancel = serde_json::json!({
            "id": 12,
            "paused": false,
            "canResume": false
        });
        let (m3, done3) = merge_download_event(&mut cache, &mut term, "update", &cancel).unwrap();
        assert!(done3);
        assert_eq!(m3["state"], "interrupted");
        assert!(cache.is_empty());

        // Resuming an interrupted download clears stale error and terminal_ids.
        let resume = serde_json::json!({
            "id": 12,
            "state": "in_progress",
            "paused": false
        });
        let (m4, done4) = merge_download_event(&mut cache, &mut term, "update", &resume).unwrap();
        assert!(!done4);
        assert!(m4.get("error").is_none());
        assert!(cache.contains_key(&12));
    }
}
