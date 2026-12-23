//! Zero-idle-CPU Steam download watcher using Linux `inotify` + `poll`.
//!
//! Monitors all Steam library `steamapps/` directories (discovered from `libraryfolders.vdf`)
//! for `appmanifest_*.acf` updates and Steam's `logs/content_log.txt` for download phase and
//! bandwidth (`Mbps`). Sleeps in `poll(..., -1)` when idle.

use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const STATE_FULLY_INSTALLED: u32 = 0x004;
const STATE_UPDATE_RUNNING: u32 = 0x100;
const STATE_UPDATE_PAUSED: u32 = 0x200;

const DEBOUNCE_MS: i32 = 350;
const RATE_FRESH: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SteamDownload {
    pub app_id: u64,
    pub name: String,
    pub phase: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub staged_done: u64,
    pub staged_total: u64,
    pub percent: Option<u8>,
    pub speed_bps: Option<u64>,
    pub paused: bool,
    pub completed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct AppManifest {
    app_id: u64,
    name: String,
    state_flags: u32,
    bytes_to_download: u64,
    bytes_downloaded: u64,
    bytes_to_stage: u64,
    bytes_staged: u64,
}

#[derive(Default)]
struct LogState {
    phases: HashMap<u64, String>,
    running_in_log: HashSet<u64>,
    completed_ids: HashSet<u64>,
    canceled_ids: HashSet<u64>,
    last_rate_bps: Option<(u64, Instant)>,
}

/// Parses `"path"` entries from `libraryfolders.vdf`.
pub fn parse_library_folders(content: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in content.lines() {
        let Some((k, v)) = parse_vdf_kv(line) else {
            continue;
        };
        if k.eq_ignore_ascii_case("path") && !v.is_empty() {
            let p = PathBuf::from(v.replace("\\\\", "\\"));
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

fn parse_vdf_kv(line: &str) -> Option<(&str, &str)> {
    let mut parts = Vec::with_capacity(2);
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && parts.len() < 2 {
        if bytes[i] == b'"' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end] != b'"' {
                if bytes[end] == b'\\' && end + 1 < bytes.len() {
                    end += 2;
                } else {
                    end += 1;
                }
            }
            if end < bytes.len() {
                parts.push(&line[start..end]);
                i = end + 1;
                continue;
            }
            break;
        }
        i += 1;
    }
    if parts.len() == 2 {
        Some((parts[0], parts[1]))
    } else {
        None
    }
}

fn parse_manifest(content: &str) -> Option<AppManifest> {
    let mut m = AppManifest::default();
    let mut in_app_state = true;
    let mut depth = 0i32;
    for raw in content.lines() {
        let line = raw.trim();
        if line == "{" {
            depth += 1;
            continue;
        }
        if line == "}" {
            depth -= 1;
            continue;
        }
        // Only read top-level AppState keys (depth == 1) so nested depot sizes don't collide.
        if depth > 1 || !in_app_state {
            continue;
        }
        if line.eq_ignore_ascii_case("\"AppState\"") {
            in_app_state = true;
            continue;
        }
        let Some((k, v)) = parse_vdf_kv(line) else {
            continue;
        };
        match k {
            "appid" => m.app_id = v.parse().unwrap_or(0),
            "name" => m.name = v.to_owned(),
            "StateFlags" => m.state_flags = v.parse().unwrap_or(0),
            "BytesToDownload" => m.bytes_to_download = v.parse().unwrap_or(0),
            "BytesDownloaded" => m.bytes_downloaded = v.parse().unwrap_or(0),
            "BytesToStage" => m.bytes_to_stage = v.parse().unwrap_or(0),
            "BytesStaged" => m.bytes_staged = v.parse().unwrap_or(0),
            _ => {}
        }
    }
    (m.app_id > 0).then_some(m)
}

fn parse_content_log_line(line: &str, state: &mut LogState, now: Instant) {
    let body = match line.find("] ") {
        Some(idx) => &line[idx + 2..],
        None => line,
    };
    let body = body.trim();
    if let Some(rest) = body.strip_prefix("Current download rate:") {
        let num = rest
            .trim()
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<f64>().ok());
        if let Some(mbps) = num
            && mbps >= 0.0
        {
            state.last_rate_bps = Some(((mbps * 125_000.0).round() as u64, now));
        }
        return;
    }

    let Some(rest) = body.strip_prefix("AppID ") else {
        return;
    };
    let mut split = rest.splitn(2, ' ');
    let Ok(app_id) = split.next().unwrap_or("").parse::<u64>() else {
        return;
    };
    let msg = split.next().unwrap_or("");

    if let Some(after) = msg.strip_prefix("App update changed : ") {
        let clean = after.trim().trim_end_matches(',');
        if clean == "None" {
            state.running_in_log.remove(&app_id);
            state.phases.remove(&app_id);
            return;
        }
        let lower = clean.to_ascii_lowercase();
        if lower.contains("downloading") {
            state.phases.insert(app_id, "Downloading".into());
            state.running_in_log.insert(app_id);
            state.canceled_ids.remove(&app_id);
        } else if lower.contains("staging") {
            state.phases.insert(app_id, "Staging".into());
            state.running_in_log.insert(app_id);
            state.canceled_ids.remove(&app_id);
        } else if lower.contains("committing") {
            state.phases.insert(app_id, "Committing".into());
            state.running_in_log.insert(app_id);
            state.canceled_ids.remove(&app_id);
        } else if lower.contains("verifying") || lower.contains("validating") {
            state.phases.insert(app_id, "Verifying".into());
            state.running_in_log.insert(app_id);
            state.canceled_ids.remove(&app_id);
        } else if lower.contains("preallocating") {
            state.phases.insert(app_id, "Preallocating".into());
            state.running_in_log.insert(app_id);
            state.canceled_ids.remove(&app_id);
        } else if lower.contains("stopping") || lower.contains("suspended") {
            state.running_in_log.remove(&app_id);
        }
        return;
    }

    if msg.contains("finished update") {
        state.completed_ids.insert(app_id);
        state.running_in_log.remove(&app_id);
        state.phases.remove(&app_id);
        return;
    }

    if msg.starts_with("scheduler finished :") {
        if msg.contains("result No Error") {
            state.completed_ids.insert(app_id);
        } else {
            state.canceled_ids.insert(app_id);
        }
        state.running_in_log.remove(&app_id);
        state.phases.remove(&app_id);
        return;
    }

    if msg.contains("canceled") || msg.contains("cancelled") {
        state.canceled_ids.insert(app_id);
        state.running_in_log.remove(&app_id);
        state.phases.remove(&app_id);
    }
}

fn compute_percent(m: &AppManifest, phase: &str) -> Option<u8> {
    if phase == "Committing" {
        return Some(99);
    }
    if m.bytes_to_download > 0 && m.bytes_downloaded < m.bytes_to_download {
        return Some(
            ((m.bytes_downloaded as f64 / m.bytes_to_download as f64) * 100.0)
                .clamp(0.0, 100.0)
                .round() as u8,
        );
    }
    if m.bytes_to_stage > 0 {
        return Some(
            ((m.bytes_staged.min(m.bytes_to_stage) as f64 / m.bytes_to_stage as f64) * 100.0)
                .clamp(0.0, 100.0)
                .round() as u8,
        );
    }
    if m.bytes_to_download > 0 {
        return Some(100);
    }
    None
}

#[derive(Default)]
struct Tracker {
    /// Apps observed actively updating during this shell session (excludes stale prior-day pauses).
    tracked: HashSet<u64>,
    last_good: HashMap<u64, SteamDownload>,
    last_bytes: HashMap<u64, (u64, Instant)>,
}

fn build_snapshot(
    manifests: &HashMap<u64, AppManifest>,
    log: &mut LogState,
    tracker: &mut Tracker,
    now: Instant,
) -> Vec<SteamDownload> {
    // 1. Add any actively running apps to `tracked`.
    for (id, m) in manifests {
        if (m.state_flags & STATE_UPDATE_RUNNING) != 0 || log.running_in_log.contains(id) {
            tracker.tracked.insert(*id);
        }
    }
    for id in &log.running_in_log {
        tracker.tracked.insert(*id);
    }

    // 2. Remove explicitly canceled tracked apps.
    let canceled: Vec<u64> = log.canceled_ids.drain().collect();
    for id in canceled {
        tracker.tracked.remove(&id);
        tracker.last_good.remove(&id);
        tracker.last_bytes.remove(&id);
    }

    let rate_bps = log
        .last_rate_bps
        .filter(|(_, t)| now.saturating_duration_since(*t) <= RATE_FRESH)
        .map(|(bps, _)| bps);

    let mut out = Vec::new();
    let mut finished_now = Vec::new();
    let tracked_ids: Vec<u64> = tracker.tracked.iter().copied().collect();
    for id in tracked_ids {
        let Some(m) = manifests.get(&id) else {
            if log.completed_ids.remove(&id)
                && let Some(mut prev) = tracker.last_good.remove(&id)
            {
                prev.completed = true;
                prev.paused = false;
                prev.percent = Some(100);
                prev.speed_bps = None;
                prev.phase = "Complete".into();
                out.push(prev);
            }
            finished_now.push(id);
            continue;
        };

        let running = (m.state_flags & STATE_UPDATE_RUNNING) != 0 || log.running_in_log.contains(&id);
        let paused = !running && (m.state_flags & STATE_UPDATE_PAUSED) != 0;
        let completed_flag = log.completed_ids.remove(&id);
        let installed_idle = !running
            && !paused
            && (m.state_flags == STATE_FULLY_INSTALLED
                || (m.bytes_to_download > 0
                    && m.bytes_downloaded >= m.bytes_to_download
                    && (m.bytes_to_stage == 0 || m.bytes_staged >= m.bytes_to_stage)));

        if completed_flag || installed_idle {
            let dl = SteamDownload {
                app_id: id,
                name: if m.name.is_empty() {
                    format!("Steam App {id}")
                } else {
                    m.name.clone()
                },
                phase: "Complete".into(),
                bytes_done: m.bytes_to_download.max(m.bytes_downloaded),
                bytes_total: m.bytes_to_download,
                staged_done: m.bytes_to_stage.max(m.bytes_staged),
                staged_total: m.bytes_to_stage,
                percent: Some(100),
                speed_bps: None,
                paused: false,
                completed: true,
            };
            out.push(dl);
            finished_now.push(id);
            continue;
        }

        if !running && !paused {
            // Neither running, paused, nor completed (e.g. removed from queue).
            finished_now.push(id);
            continue;
        }

        let phase = if paused {
            "Paused".to_owned()
        } else {
            log.phases
                .get(&id)
                .cloned()
                .unwrap_or_else(|| {
                    if m.bytes_to_download > 0 && m.bytes_downloaded < m.bytes_to_download {
                        "Downloading".into()
                    } else if m.bytes_to_stage > 0 && m.bytes_staged < m.bytes_to_stage {
                        "Staging".into()
                    } else {
                        "Updating".into()
                    }
                })
        };

        let speed = if paused {
            None
        } else if let Some(bps) = rate_bps.filter(|b| *b > 0) {
            Some(bps)
        } else if let Some((prev_b, prev_t)) = tracker.last_bytes.get(&id).copied() {
            let dt = now.saturating_duration_since(prev_t).as_secs_f64();
            if dt >= 0.5 && m.bytes_downloaded >= prev_b {
                Some(((m.bytes_downloaded - prev_b) as f64 / dt) as u64)
            } else {
                tracker.last_good.get(&id).and_then(|g| g.speed_bps)
            }
        } else {
            None
        };
        tracker.last_bytes.insert(id, (m.bytes_downloaded, now));

        let dl = SteamDownload {
            app_id: id,
            name: if m.name.is_empty() {
                format!("Steam App {id}")
            } else {
                m.name.clone()
            },
            percent: compute_percent(m, &phase),
            phase,
            bytes_done: m.bytes_downloaded,
            bytes_total: m.bytes_to_download,
            staged_done: m.bytes_staged,
            staged_total: m.bytes_to_stage,
            speed_bps: speed,
            paused,
            completed: false,
        };
        tracker.last_good.insert(id, dl.clone());
        out.push(dl);
    }

    for id in finished_now {
        tracker.tracked.remove(&id);
        tracker.last_good.remove(&id);
        tracker.last_bytes.remove(&id);
    }
    log.completed_ids.clear();

    out.sort_by_key(|d| d.app_id);
    out
}

fn discover_steam_paths() -> (Vec<PathBuf>, Option<PathBuf>) {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return (Vec::new(), None);
    };
    let mut roots = Vec::new();
    for rel in [".local/share/Steam", ".steam/steam"] {
        let p = home.join(rel);
        if p.is_dir() {
            let canon = fs::canonicalize(&p).unwrap_or(p);
            if !roots.contains(&canon) {
                roots.push(canon);
            }
        }
    }
    let mut steamapps = Vec::new();
    let mut log_path = None;
    for root in &roots {
        let sa = root.join("steamapps");
        if sa.is_dir() {
            let canon = fs::canonicalize(&sa).unwrap_or(sa.clone());
            if !steamapps.contains(&canon) {
                steamapps.push(canon);
            }
            let vdf = sa.join("libraryfolders.vdf");
            if let Ok(text) = fs::read_to_string(&vdf) {
                for lib in parse_library_folders(&text) {
                    let lib_sa = lib.join("steamapps");
                    if lib_sa.is_dir() {
                        let c = fs::canonicalize(&lib_sa).unwrap_or(lib_sa);
                        if !steamapps.contains(&c) {
                            steamapps.push(c);
                        }
                    }
                }
            }
        }
        if log_path.is_none() {
            let logs = root.join("logs");
            if logs.is_dir() {
                log_path = Some(logs.join("content_log.txt"));
            }
        }
    }
    (steamapps, log_path)
}

fn read_all_manifests(dirs: &[PathBuf]) -> HashMap<u64, AppManifest> {
    let mut out = HashMap::new();
    for dir in dirs {
        let Ok(rd) = fs::read_dir(dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let name = entry.file_name();
            let s = name.to_string_lossy();
            if s.starts_with("appmanifest_")
                && s.ends_with(".acf")
                && let Ok(text) = fs::read_to_string(entry.path())
                && let Some(m) = parse_manifest(&text)
            {
                out.insert(m.app_id, m);
            }
        }
    }
    out
}

fn read_new_log_lines(path: &Path, offset: &mut u64, log_state: &mut LogState, now: Instant) {
    let Ok(mut file) = File::open(path) else {
        return;
    };
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return;
    };
    if len < *offset {
        *offset = 0;
    }
    if len == *offset {
        return;
    }
    if file.seek(SeekFrom::Start(*offset)).is_err() {
        return;
    }
    let mut buf = String::new();
    if file.read_to_string(&mut buf).is_err() {
        return;
    }
    if let Some(last_nl) = buf.rfind('\n') {
        for line in buf[..last_nl].lines() {
            parse_content_log_line(line, log_state, now);
        }
        *offset += (last_nl + 1) as u64;
    }
}

fn add_watch(fd: i32, path: &Path, mask: u32) -> i32 {
    let Ok(c) = CString::new(path.as_os_str().as_bytes()) else {
        return -1;
    };
    unsafe { libc::inotify_add_watch(fd, c.as_ptr(), mask) }
}

/// Spawns the `inotify`-backed Steam watcher thread, forwarding snapshot diffs via `on_update`.
pub fn install(on_update: impl Fn(Vec<SteamDownload>) + Send + 'static) {
    let (steamapps, log_path) = discover_steam_paths();
    if steamapps.is_empty() && log_path.is_none() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("steam-watch".into())
        .spawn(move || {
            let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
            if fd < 0 {
                return;
            }
            let dir_mask =
                libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_DELETE;
            let mut watched = 0usize;
            for dir in &steamapps {
                if add_watch(fd, dir, dir_mask) >= 0 {
                    watched += 1;
                }
            }
            let mut log_offset = 0u64;
            if let Some(ref lp) = log_path {
                if let Some(logs_dir) = lp.parent()
                    && add_watch(fd, logs_dir, libc::IN_MODIFY | libc::IN_MOVED_TO | libc::IN_CREATE)
                        >= 0
                {
                    watched += 1;
                }
                // Start at EOF so past downloads are never replayed.
                log_offset = fs::metadata(lp).map(|m| m.len()).unwrap_or(0);
            }
            if watched == 0 {
                unsafe { libc::close(fd) };
                return;
            }

            let mut log_state = LogState::default();
            let mut tracker = Tracker::default();
            let mut last_emitted: Vec<SteamDownload> = Vec::new();
            let mut dirty = false;
            let mut buf = [0u8; 4096];

            loop {
                let mut pfd = libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                let timeout = if dirty { DEBOUNCE_MS } else { -1 };
                let ret = unsafe { libc::poll(&mut pfd, 1, timeout) };
                if ret < 0 {
                    let err = std::io::Error::last_os_error();
                    if err.kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    break;
                }
                if ret > 0 && (pfd.revents & libc::POLLIN) != 0 {
                    let _ = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
                    dirty = true;
                    continue;
                }
                // Debounce expired — scan manifests + incremental content_log.txt.
                dirty = false;
                let now = Instant::now();
                if let Some(ref lp) = log_path {
                    read_new_log_lines(lp, &mut log_offset, &mut log_state, now);
                }
                let manifests = read_all_manifests(&steamapps);
                let snap = build_snapshot(&manifests, &mut log_state, &mut tracker, now);
                let has_completed = snap.iter().any(|d| d.completed);
                if snap != last_emitted || has_completed {
                    last_emitted = snap.iter().filter(|d| !d.completed).cloned().collect();
                    on_update(snap);
                }
            }
            unsafe { libc::close(fd) };
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_library_folders_vdf_and_manifest() {
        let vdf = r#"
"libraryfolders"
{
    "0"
    {
        "path" "/home/user/.local/share/Steam"
    }
    "1"
    {
        "path" "/mnt/games/SteamLibrary"
    }
}
"#;
        let libs = parse_library_folders(vdf);
        assert_eq!(
            libs,
            vec![
                PathBuf::from("/home/user/.local/share/Steam"),
                PathBuf::from("/mnt/games/SteamLibrary"),
            ]
        );

        let acf = r#"
"AppState"
{
    "appid" "2149010"
    "name" "Little Nightmares Enhanced Edition"
    "StateFlags" "1282"
    "BytesToDownload" "4000"
    "BytesDownloaded" "1000"
    "BytesToStage" "8000"
    "BytesStaged" "2000"
    "InstalledDepots"
    {
        "2149011"
        {
            "size" "999999"
        }
    }
}
"#;
        let m = parse_manifest(acf).unwrap();
        assert_eq!(m.app_id, 2149010);
        assert_eq!(m.name, "Little Nightmares Enhanced Edition");
        assert_eq!(m.bytes_downloaded, 1000);
        assert_eq!(m.bytes_to_download, 4000);
        assert_eq!(compute_percent(&m, "Downloading"), Some(25));
    }

    #[test]
    fn ignores_stale_paused_apps_and_tracks_live_download_to_completion() {
        let now = Instant::now();
        let mut log = LogState::default();
        let mut tracker = Tracker::default();

        // Stale paused update already on disk at startup must be ignored.
        let mut manifests = HashMap::new();
        manifests.insert(
            100,
            AppManifest {
                app_id: 100,
                name: "Old Paused".into(),
                state_flags: STATE_UPDATE_PAUSED | 1024,
                bytes_to_download: 1000,
                bytes_downloaded: 200,
                ..Default::default()
            },
        );
        assert!(build_snapshot(&manifests, &mut log, &mut tracker, now).is_empty());

        // Active download starts.
        parse_content_log_line(
            "[2026-12-21 16:04:59] AppID 200 App update changed : Running Update,Downloading,Staging,",
            &mut log,
            now,
        );
        parse_content_log_line(
            "[2026-12-21 16:05:36] Current download rate: 800.0 Mbps",
            &mut log,
            now,
        );
        manifests.insert(
            200,
            AppManifest {
                app_id: 200,
                name: "Cool Game".into(),
                state_flags: STATE_UPDATE_RUNNING | 1024,
                bytes_to_download: 1000,
                bytes_downloaded: 500,
                ..Default::default()
            },
        );
        let snap1 = build_snapshot(&manifests, &mut log, &mut tracker, now);
        assert_eq!(snap1.len(), 1);
        assert_eq!(snap1[0].app_id, 200);
        assert_eq!(snap1[0].percent, Some(50));
        assert_eq!(snap1[0].speed_bps, Some(100_000_000));
        assert!(!snap1[0].paused);

        // User pauses the active download -> remains visible as Paused.
        manifests.get_mut(&200).unwrap().state_flags = STATE_UPDATE_PAUSED | 1024;
        parse_content_log_line(
            "[2026-12-21 16:05:40] AppID 200 App update changed : None",
            &mut log,
            now,
        );
        let snap2 = build_snapshot(&manifests, &mut log, &mut tracker, now);
        assert_eq!(snap2.len(), 1);
        assert!(snap2[0].paused);

        // Download finishes cleanly.
        manifests.get_mut(&200).unwrap().state_flags = STATE_FULLY_INSTALLED;
        manifests.get_mut(&200).unwrap().bytes_downloaded = 1000;
        parse_content_log_line(
            "[2026-12-21 16:05:44] AppID 200 finished update, 1 mounted depots",
            &mut log,
            now,
        );
        let snap3 = build_snapshot(&manifests, &mut log, &mut tracker, now);
        assert_eq!(snap3.len(), 1);
        assert!(snap3[0].completed);
        assert_eq!(snap3[0].percent, Some(100));
    }
}
