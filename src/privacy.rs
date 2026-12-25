//! Active capture / privacy indicator tracking:
//! - Microphone streams reactively via `anti_webui::shell::audio().streams()`.
//! - Screen share/recording and webcam streams on a lightweight background thread (`pw-dump` +
//!   `/proc/<pid>/fd` V4L2 check, pushing diffs via `ui_channel`).
//!
//! Never reads `/dev/nvidia*` or wakes the discrete GPU.

use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use anti_webui::shell::{AudioDevice, AudioStream};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const VIDEO_POLL_INTERVAL: Duration = Duration::from_millis(2500);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CaptureKind {
    Screen,
    Camera,
    Microphone,
}

impl CaptureKind {
    pub fn peek_label(self) -> &'static str {
        match self {
            Self::Screen => "Screen",
            Self::Camera => "Camera",
            Self::Microphone => "Mic",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Screen => "Screen sharing",
            Self::Camera => "Camera",
            Self::Microphone => "Microphone",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureEntry {
    pub kind: CaptureKind,
    pub app: String,
    pub detail: String,
    pub pid: Option<u32>,
    pub started_at: Option<Instant>,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PrivacyState {
    pub entries: Vec<CaptureEntry>,
    /// Session start while any capture is active (keeps session-hide keys stable).
    pub started_at: Option<Instant>,
    /// Increments only when a capture entry is newly added (never when one stops).
    pub add_rev: u64,
    /// Highest-priority newly started capture for the 3.8s peek banner.
    pub last_added: Option<(CaptureKind, String)>,
}

/// Deduplicated active capture kinds in canonical order with `all_muted` per kind.
pub fn active_kind_states(entries: &[CaptureEntry]) -> Vec<(CaptureKind, bool)> {
    [
        CaptureKind::Screen,
        CaptureKind::Camera,
        CaptureKind::Microphone,
    ]
    .into_iter()
    .filter_map(|k| {
        let mut found = false;
        let mut all_muted = true;
        for e in entries.iter().filter(|e| e.kind == k) {
            found = true;
            if !e.muted {
                all_muted = false;
            }
        }
        found.then_some((k, all_muted))
    })
    .collect()
}

#[cfg(test)]
pub fn active_kinds(entries: &[CaptureEntry]) -> Vec<CaptureKind> {
    active_kind_states(entries)
        .into_iter()
        .map(|(k, _)| k)
        .collect()
}

#[cfg(test)]
pub fn primary_kind(entries: &[CaptureEntry]) -> Option<CaptureKind> {
    entries.iter().map(|e| e.kind).min()
}

#[derive(Default)]
struct PrivacyTracker {
    entry_starts: HashMap<(CaptureKind, String), Instant>,
    prev_keys: HashSet<(CaptureKind, String)>,
    session_started_at: Option<Instant>,
    add_rev: u64,
    last_added: Option<(CaptureKind, String)>,
}

impl PrivacyTracker {
    fn reconcile(&mut self, mut entries: Vec<CaptureEntry>, now: Instant) -> PrivacyState {
        entries.sort_by_key(|e| (e.kind, e.app.to_lowercase()));
        let current_keys: HashSet<(CaptureKind, String)> = entries
            .iter()
            .map(|e| (e.kind, e.app.to_lowercase()))
            .collect();

        if let Some(first_added) = entries
            .iter()
            .find(|e| !e.muted && !self.prev_keys.contains(&(e.kind, e.app.to_lowercase())))
        {
            self.add_rev += 1;
            self.last_added = Some((first_added.kind, first_added.app.clone()));
        }

        for entry in &mut entries {
            let key = (entry.kind, entry.app.to_lowercase());
            if entry.muted {
                self.entry_starts.remove(&key);
                entry.started_at = None;
            } else {
                let started = *self.entry_starts.entry(key).or_insert(now);
                entry.started_at = Some(started);
            }
        }

        self.entry_starts.retain(|k, _| current_keys.contains(k));
        self.prev_keys = current_keys;

        if entries.is_empty() {
            self.session_started_at = None;
            self.last_added = None;
        } else if self.session_started_at.is_none() {
            self.session_started_at = Some(now);
        }

        PrivacyState {
            entries,
            started_at: self.session_started_at,
            add_rev: self.add_rev,
            last_added: self.last_added.clone(),
        }
    }
}

pub fn accent_for(kind: CaptureKind) -> Color {
    match kind {
        CaptureKind::Screen => rgb(0xff5f57),
        CaptureKind::Camera => rgb(0x28c840),
        CaptureKind::Microphone => rgb(0xfebc2e),
    }
}

pub fn muted_color() -> Color {
    rgba(0x94a3b800).with_alpha(0.68)
}

thread_local! {
    static VIDEO: Cell<Option<Signal<Vec<CaptureEntry>>>> = const { Cell::new(None) };
    static STATE: Cell<Option<Memo<PrivacyState>>> = const { Cell::new(None) };
    static DEMO: Cell<Option<Signal<Option<PrivacyState>>>> = const { Cell::new(None) };
    static STARTED: Cell<bool> = const { Cell::new(false) };
}

fn demo_signal() -> Signal<Option<PrivacyState>> {
    DEMO.with(|cell| {
        if let Some(s) = cell.get() {
            return s;
        }
        let (sig, _) = create_root(|| signal(None::<PrivacyState>));
        cell.set(Some(sig));
        sig
    })
}

fn video_signal() -> Signal<Vec<CaptureEntry>> {
    VIDEO.with(|cell| {
        if let Some(s) = cell.get() {
            return s;
        }
        let (sig, _) = create_root(|| signal(Vec::<CaptureEntry>::new()));
        cell.set(Some(sig));
        sig
    })
}

/// Starts the background `pw-dump` + V4L2 privacy watcher once.
pub fn install() {
    let _ = state();
    if STARTED.with(|s| s.replace(true)) {
        return;
    }
    let video = video_signal();
    let to_ui = ui_channel(move |entries: Vec<CaptureEntry>| {
        if video.is_alive() && video.with_untracked(|cur| *cur != entries) {
            video.set(entries);
        }
    });
    let _ = std::thread::Builder::new()
        .name("shoji-bar-4 privacy".into())
        .spawn(move || {
            let mut last = Vec::new();
            loop {
                let entries = merge_video_entries(poll_pw_dump_video(), scan_v4l2_clients());
                if entries != last {
                    last = entries.clone();
                    to_ui.send(entries);
                }
                std::thread::sleep(VIDEO_POLL_INTERVAL);
            }
        });
}

/// Reactive combined privacy state (Microphone + Screen + Camera).
pub fn state() -> Memo<PrivacyState> {
    STATE.with(|cell| {
        if let Some(m) = cell.get() {
            return m;
        }
        let video = video_signal();
        let demo = demo_signal();
        let (m, _) = create_root(|| {
            let a = audio();
            let tracker = RefCell::new(PrivacyTracker::default());
            memo(move || {
                if let Some(preview) = demo.get() {
                    return preview;
                }
                let mut entries = video.get();
                let default_src = a.default_source();
                entries.extend(collect_active_mic_entries(
                    &a.streams(),
                    &a.sources(),
                    &a.sinks(),
                    default_src.as_ref(),
                ));
                tracker.borrow_mut().reconcile(entries, Instant::now())
            })
        });
        cell.set(Some(m));
        m
    })
}

/// Seeds deterministic demo privacy capture state for headless `preview`.
pub(crate) fn seed_preview_demo() {
    let now = Instant::now();
    let ago = |secs| now.checked_sub(Duration::from_secs(secs)).unwrap_or(now);
    demo_signal().set(Some(PrivacyState {
        entries: vec![
            CaptureEntry {
                kind: CaptureKind::Screen,
                app: "Vesktop".to_owned(),
                detail: "Screen Share".to_owned(),
                pid: None,
                started_at: Some(ago(84)),
                muted: false,
            },
            CaptureEntry {
                kind: CaptureKind::Camera,
                app: "USB Webcam".to_owned(),
                detail: "/dev/video0".to_owned(),
                pid: None,
                started_at: Some(ago(42)),
                muted: false,
            },
            CaptureEntry {
                kind: CaptureKind::Microphone,
                app: "Vesktop".to_owned(),
                detail: "Voice Channel".to_owned(),
                pid: None,
                started_at: Some(ago(195)),
                muted: false,
            },
        ],
        started_at: Some(ago(195)),
        add_rev: 1,
        last_added: Some((CaptureKind::Screen, "Vesktop".to_owned())),
    }));
}

fn collect_active_mic_entries(
    streams: &[AudioStream],
    sources: &[AudioDevice],
    sinks: &[AudioDevice],
    default_source: Option<&AudioDevice>,
) -> Vec<CaptureEntry> {
    let mut entries: Vec<CaptureEntry> = Vec::new();
    let mut seen_mics: HashMap<String, usize> = HashMap::new();
    for stream in streams {
        if !stream.input || !stream.running {
            continue;
        }
        if is_ignored_mic_stream(stream.pid, &stream.app_name, &stream.media_name) {
            continue;
        }
        // Skip desktop-audio / loopback monitor streams (e.g. screen-share audio capture).
        if let Some(tid) = stream.target {
            let targets_sink = sinks.iter().any(|s| s.id == tid);
            let targets_monitor = sources
                .iter()
                .any(|s| s.id == tid && s.name.ends_with(".monitor"));
            if targets_sink || targets_monitor {
                continue;
            }
        }
        // Keep hardware / system-muted mics visible as muted rather than hiding them.
        let linked_source = stream
            .target
            .and_then(|tid| sources.iter().find(|s| s.id == tid))
            .or(default_source);
        let muted = stream.muted || linked_source.is_some_and(|s| s.muted);
        let app = if stream.app_name.trim().is_empty() {
            "Audio capture".to_owned()
        } else {
            stream.app_name.clone()
        };
        let key = app.to_lowercase();
        if let Some(&idx) = seen_mics.get(&key) {
            if !muted {
                entries[idx].muted = false;
            }
        } else {
            seen_mics.insert(key, entries.len());
            entries.push(CaptureEntry {
                kind: CaptureKind::Microphone,
                app,
                detail: stream.media_name.clone(),
                pid: stream.pid,
                started_at: None,
                muted,
            });
        }
    }
    entries
}

fn is_ignored_mic_stream(pid: Option<u32>, app_name: &str, media_name: &str) -> bool {
    if pid == Some(std::process::id()) {
        return true;
    }
    let app = app_name.to_ascii_lowercase();
    let media = media_name.to_ascii_lowercase();
    if media == "peak detect" || media.contains("shoji-spectrum") {
        return true;
    }
    matches!(
        app.as_str(),
        "pavucontrol" | "pulseaudio volume control" | "shoji-bar-4" | "easyeffects"
    )
}

fn poll_pw_dump_video() -> Vec<CaptureEntry> {
    let output = Command::new("pw-dump")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_pw_dump_video(&text)
}

/// Parses `pw-dump` JSON output for actively running video capture / screen-share / camera nodes.
pub fn parse_pw_dump_video(json: &str) -> Vec<CaptureEntry> {
    let Ok(Value::Array(objects)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let mut candidates: Vec<(CaptureEntry, bool)> = Vec::new();
    let mut seen_candidates = HashSet::new();

    for obj in objects {
        if obj.get("type").and_then(Value::as_str) != Some("PipeWire:Interface:Node") {
            continue;
        }
        let Some(info) = obj.get("info") else {
            continue;
        };
        if info.get("state").and_then(Value::as_str) != Some("running") {
            continue;
        }
        let Some(props) = info.get("props").and_then(Value::as_object) else {
            continue;
        };
        let prop_str = |k: &str| props.get(k).and_then(Value::as_str).unwrap_or("");
        let media_class = prop_str("media.class");
        let node_name = prop_str("node.name");
        let node_desc = prop_str("node.description");
        let media_name = prop_str("media.name");
        let app_name = prop_str("application.name");
        let app_bin = prop_str("application.process.binary");
        let portal_app = prop_str("pipewire.access.portal.app_id");

        let stream_pid = props
            .get("application.process.id")
            .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
            .map(|p| p as u32);
        if stream_pid == Some(std::process::id())
            || app_bin.eq_ignore_ascii_case("shoji-bar-4")
            || app_name.eq_ignore_ascii_case("shoji-bar-4")
            || media_name.to_ascii_lowercase().contains("shoji-spectrum")
        {
            continue;
        }

        let haystack = format!(
            "{media_class} {node_name} {node_desc} {media_name} {app_name} {app_bin} {portal_app}"
        )
        .to_ascii_lowercase();

        let is_screen_hint = [
            "screen",
            "monitor",
            "window",
            "desktop",
            "portal",
            "xdpw",
            "shoji",
            "screencast",
            "wf-recorder",
            "gpu-screen-recorder",
            "grim",
        ]
        .iter()
        .any(|k| haystack.contains(k));

        let is_camera_hint = [
            "v4l2",
            "libcamera",
            "webcam",
            "camera",
            "video4linux",
            "uvc",
        ]
        .iter()
        .any(|k| haystack.contains(k));

        let kind = match media_class {
            "Stream/Input/Video" => {
                if is_camera_hint && !is_screen_hint {
                    CaptureKind::Camera
                } else if is_screen_hint || !portal_app.is_empty() {
                    CaptureKind::Screen
                } else {
                    CaptureKind::Screen
                }
            }
            "Stream/Output/Video" if is_screen_hint => CaptureKind::Screen,
            "Video/Source" if is_camera_hint => CaptureKind::Camera,
            "Video/Source" if is_screen_hint => CaptureKind::Screen,
            _ => continue,
        };
        let is_consumer = media_class == "Stream/Input/Video";

        let app = [app_name, portal_app, app_bin, node_desc, node_name]
            .into_iter()
            .find(|s| !s.trim().is_empty())
            .unwrap_or(match kind {
                CaptureKind::Screen => "Screen capture",
                CaptureKind::Camera => "Camera",
                CaptureKind::Microphone => "Microphone",
            })
            .to_owned();

        let detail = if !media_name.is_empty() && media_name != app {
            media_name.to_owned()
        } else if !node_desc.is_empty() && node_desc != app {
            node_desc.to_owned()
        } else {
            String::new()
        };

        let pid = props
            .get("application.process.id")
            .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
            .map(|p| p as u32);

        if seen_candidates.insert((kind, is_consumer, app.to_lowercase())) {
            candidates.push((
                CaptureEntry {
                    kind,
                    app,
                    detail,
                    pid,
                    started_at: None,
                    muted: false,
                },
                is_consumer,
            ));
        }
    }

    let has_screen_consumer = candidates
        .iter()
        .any(|(e, is_consumer)| e.kind == CaptureKind::Screen && *is_consumer);
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for (entry, is_consumer) in candidates {
        if entry.kind == CaptureKind::Screen && has_screen_consumer && !is_consumer {
            continue;
        }
        if seen.insert((entry.kind, entry.app.to_lowercase())) {
            entries.push(entry);
        }
    }

    entries.sort_by_key(|e| (e.kind, e.app.to_lowercase()));
    entries
}

fn merge_video_entries(
    mut entries: Vec<CaptureEntry>,
    v4l2_entries: Vec<CaptureEntry>,
) -> Vec<CaptureEntry> {
    for entry in v4l2_entries {
        let dup = entries.iter().any(|e| {
            e.kind == CaptureKind::Camera
                && (e.pid.is_some() && e.pid == entry.pid || e.app.eq_ignore_ascii_case(&entry.app))
        });
        if !dup {
            entries.push(entry);
        }
    }
    let has_attributed_camera = entries
        .iter()
        .any(|e| e.kind == CaptureKind::Camera && e.pid.is_some());
    if has_attributed_camera {
        entries.retain(|e| e.kind != CaptureKind::Camera || e.pid.is_some());
    }
    entries.sort_by_key(|e| (e.kind, e.app.to_lowercase()));
    entries
}

/// Scans `/proc/<pid>/fd` symlinks for open `/dev/video*` handles (direct V4L2 camera users).
/// Never touches `/dev/nvidia*`.
fn scan_v4l2_clients() -> Vec<CaptureEntry> {
    if !Path::new("/sys/class/video4linux").exists() {
        return Vec::new();
    }
    let Ok(procs) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let my_pid = std::process::id();
    let mut entries = Vec::new();
    let mut seen_pids = HashSet::new();

    for proc_entry in procs.flatten() {
        let name = proc_entry.file_name();
        let Some(pid_str) = name.to_str() else {
            continue;
        };
        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };
        if pid == my_pid {
            continue;
        }
        let fd_dir = proc_entry.path().join("fd");
        let Ok(fds) = std::fs::read_dir(fd_dir) else {
            continue;
        };
        let mut device = None;
        for fd in fds.flatten() {
            let Ok(target) = std::fs::read_link(fd.path()) else {
                continue;
            };
            let target = target.to_string_lossy();
            if target.starts_with("/dev/video") {
                device = Some(target.into_owned());
                break;
            }
        }
        let Some(dev) = device else {
            continue;
        };
        if !seen_pids.insert(pid) {
            continue;
        }
        let comm = std::fs::read_to_string(proc_entry.path().join("comm"))
            .map(|s| s.trim().to_owned())
            .unwrap_or_else(|_| format!("PID {pid}"));
        let low = comm.to_ascii_lowercase();
        // Skip PipeWire/WirePlumber itself when it only probes or proxies video nodes.
        if matches!(low.as_str(), "pipewire" | "wireplumber" | "pipewire-pulse") {
            continue;
        }
        entries.push(CaptureEntry {
            kind: CaptureKind::Camera,
            app: comm,
            detail: dev,
            pid: Some(pid),
            started_at: None,
            muted: false,
        });
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_running_screen_and_camera_nodes_from_pw_dump() {
        let sample = r#"[
            {
                "id": 42,
                "type": "PipeWire:Interface:Node",
                "info": {
                    "state": "running",
                    "props": {
                        "media.class": "Stream/Input/Video",
                        "application.name": "Vesktop",
                        "media.name": "Screen Share",
                        "pipewire.access.portal.app_id": "vesktop",
                        "application.process.id": 1234
                    }
                }
            },
            {
                "id": 43,
                "type": "PipeWire:Interface:Node",
                "info": {
                    "state": "suspended",
                    "props": {
                        "media.class": "Video/Source",
                        "node.name": "v4l2_input.pci-0000_00_14.0",
                        "node.description": "Integrated Camera"
                    }
                }
            },
            {
                "id": 44,
                "type": "PipeWire:Interface:Node",
                "info": {
                    "state": "running",
                    "props": {
                        "media.class": "Video/Source",
                        "node.name": "v4l2_input.pci-0000_00_14.0",
                        "node.description": "USB Webcam"
                    }
                }
            },
            {
                "id": 45,
                "type": "PipeWire:Interface:Node",
                "info": {
                    "state": "running",
                    "props": {
                        "media.class": "Stream/Output/Audio",
                        "application.name": "Spotify"
                    }
                }
            }
        ]"#;

        let entries = parse_pw_dump_video(sample);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].kind, CaptureKind::Screen);
        assert_eq!(entries[0].app, "Vesktop");
        assert_eq!(entries[0].pid, Some(1234));
        assert_eq!(entries[1].kind, CaptureKind::Camera);
        assert_eq!(entries[1].app, "USB Webcam");
        assert_eq!(primary_kind(&entries), Some(CaptureKind::Screen));
    }

    fn make_entry(kind: CaptureKind, app: &str) -> CaptureEntry {
        CaptureEntry {
            kind,
            app: app.to_owned(),
            detail: String::new(),
            pid: None,
            started_at: None,
            muted: false,
        }
    }

    fn make_muted_entry(kind: CaptureKind, app: &str) -> CaptureEntry {
        CaptureEntry {
            muted: true,
            ..make_entry(kind, app)
        }
    }

    #[test]
    fn active_kinds_deduplicates_in_canonical_order() {
        let entries = vec![
            make_entry(CaptureKind::Microphone, "Vesktop"),
            make_entry(CaptureKind::Microphone, "OBS"),
            make_entry(CaptureKind::Camera, "USB Webcam"),
            make_entry(CaptureKind::Screen, "Vesktop"),
            make_entry(CaptureKind::Screen, "wf-recorder"),
        ];
        assert_eq!(
            active_kinds(&entries),
            vec![
                CaptureKind::Screen,
                CaptureKind::Camera,
                CaptureKind::Microphone,
            ]
        );
        // All-muted kind reports muted = true; mixed reports muted = false.
        let all_muted = vec![
            make_muted_entry(CaptureKind::Microphone, "Vesktop"),
            make_muted_entry(CaptureKind::Microphone, "OBS"),
        ];
        assert_eq!(
            active_kind_states(&all_muted),
            vec![(CaptureKind::Microphone, true)]
        );
        let mixed = vec![
            make_muted_entry(CaptureKind::Microphone, "Vesktop"),
            make_entry(CaptureKind::Microphone, "OBS"),
        ];
        assert_eq!(
            active_kind_states(&mixed),
            vec![(CaptureKind::Microphone, false)]
        );
    }

    #[test]
    fn tracker_preserves_per_entry_timers_and_peeks_only_on_additions() {
        let mut tracker = PrivacyTracker::default();
        let t0 = Instant::now();
        let t30 = t0 + Duration::from_secs(30);
        let t60 = t0 + Duration::from_secs(60);
        let t90 = t0 + Duration::from_secs(90);

        // Start microphone at t0.
        let s1 = tracker.reconcile(vec![make_entry(CaptureKind::Microphone, "Vesktop")], t0);
        assert_eq!(s1.add_rev, 1);
        assert_eq!(
            s1.last_added,
            Some((CaptureKind::Microphone, "Vesktop".to_owned()))
        );
        assert_eq!(s1.entries[0].started_at, Some(t0));
        assert_eq!(s1.started_at, Some(t0));

        // Add camera at t30: mic keeps t0, camera gets t30, add_rev increments.
        let s2 = tracker.reconcile(
            vec![
                make_entry(CaptureKind::Microphone, "Vesktop"),
                make_entry(CaptureKind::Camera, "USB Webcam"),
            ],
            t30,
        );
        assert_eq!(s2.add_rev, 2);
        assert_eq!(
            s2.last_added,
            Some((CaptureKind::Camera, "USB Webcam".to_owned()))
        );
        assert_eq!(s2.entries[0].kind, CaptureKind::Camera);
        assert_eq!(s2.entries[0].started_at, Some(t30));
        assert_eq!(s2.entries[1].kind, CaptureKind::Microphone);
        assert_eq!(s2.entries[1].started_at, Some(t0));
        assert_eq!(s2.started_at, Some(t0));

        // Remove camera at t60: mic keeps t0, add_rev must NOT increment.
        let s3 = tracker.reconcile(vec![make_entry(CaptureKind::Microphone, "Vesktop")], t60);
        assert_eq!(s3.add_rev, 2);
        assert_eq!(s3.entries.len(), 1);
        assert_eq!(s3.entries[0].started_at, Some(t0));

        // Re-add camera at t90: camera gets fresh t90, add_rev increments.
        let s4 = tracker.reconcile(
            vec![
                make_entry(CaptureKind::Microphone, "Vesktop"),
                make_entry(CaptureKind::Camera, "USB Webcam"),
            ],
            t90,
        );
        assert_eq!(s4.add_rev, 3);
        assert_eq!(
            s4.last_added,
            Some((CaptureKind::Camera, "USB Webcam".to_owned()))
        );
        assert_eq!(s4.entries[0].started_at, Some(t90));
        assert_eq!(s4.entries[1].started_at, Some(t0));

        // Clearing all entries resets session start and last_added.
        let s5 = tracker.reconcile(Vec::new(), t90 + Duration::from_secs(10));
        assert_eq!(s5.add_rev, 3);
        assert_eq!(s5.started_at, None);
        assert_eq!(s5.last_added, None);
        assert!(s5.entries.is_empty());
    }

    fn make_device(id: u32, name: &str, muted: bool) -> AudioDevice {
        AudioDevice {
            id,
            name: name.to_owned(),
            description: name.to_owned(),
            volume: 1.0,
            muted,
            channels: 2,
            volumes: vec![1.0; 2],
            positions: Vec::new(),
            card: None,
            ports: Vec::new(),
            port: None,
        }
    }

    fn make_mic_stream(
        id: u32,
        app: &str,
        running: bool,
        muted: bool,
        target: Option<u32>,
    ) -> AudioStream {
        AudioStream {
            id,
            app_name: app.to_owned(),
            media_name: "RecordStream".to_owned(),
            icon_name: String::new(),
            binary: String::new(),
            role: String::new(),
            volume: 1.0,
            muted,
            input: true,
            running,
            pid: Some(1000 + id),
            target,
        }
    }

    #[test]
    fn tracker_clears_timer_while_muted_and_restarts_on_unmute() {
        let mut tracker = PrivacyTracker::default();
        let t0 = Instant::now();
        let t30 = t0 + Duration::from_secs(30);
        let t60 = t0 + Duration::from_secs(60);

        let s1 = tracker.reconcile(vec![make_entry(CaptureKind::Microphone, "Vesktop")], t0);
        assert_eq!(s1.add_rev, 1);
        assert_eq!(s1.entries[0].started_at, Some(t0));
        assert!(!s1.entries[0].muted);

        let s2 = tracker.reconcile(
            vec![make_muted_entry(CaptureKind::Microphone, "Vesktop")],
            t30,
        );
        assert_eq!(s2.add_rev, 1);
        assert!(s2.entries[0].muted);
        assert_eq!(s2.entries[0].started_at, None);

        let s3 = tracker.reconcile(vec![make_entry(CaptureKind::Microphone, "Vesktop")], t60);
        assert_eq!(s3.add_rev, 1);
        assert!(!s3.entries[0].muted);
        assert_eq!(s3.entries[0].started_at, Some(t60));
    }

    #[test]
    fn mic_filtering_marks_muted_sources_and_ignores_corked_and_monitors() {
        let mic_live = make_device(59, "alsa_input.analog-stereo", false);
        let mic_muted = make_device(60, "alsa_input.usb-mic", true);
        let monitor_src = make_device(61, "alsa_output.analog-stereo.monitor", false);
        let sink = make_device(58, "alsa_output.analog-stereo", false);
        let sources = vec![mic_live.clone(), mic_muted, monitor_src];
        let sinks = vec![sink];

        let streams = vec![
            // Active unmuted stream on unmuted source -> included (live).
            make_mic_stream(1, "Vesktop", true, false, Some(59)),
            // Linked source is muted -> included (muted).
            make_mic_stream(2, "OBS", true, false, Some(60)),
            // Corked / suspended stream -> excluded.
            make_mic_stream(3, "Zoom", false, false, Some(59)),
            // Stream itself muted -> included (muted).
            make_mic_stream(4, "Firefox", true, true, Some(59)),
            // Targets a sink ID (desktop audio) -> excluded.
            make_mic_stream(5, "ScreenAudioSink", true, false, Some(58)),
            // Targets a .monitor source (desktop audio) -> excluded.
            make_mic_stream(6, "ScreenAudioMonitor", true, false, Some(61)),
        ];

        let active = collect_active_mic_entries(&streams, &sources, &sinks, Some(&mic_live));
        assert_eq!(active.len(), 3);
        assert_eq!(active[0].app, "Vesktop");
        assert!(!active[0].muted);
        assert_eq!(active[0].pid, Some(1001));
        assert_eq!(active[1].app, "OBS");
        assert!(active[1].muted);
        assert_eq!(active[2].app, "Firefox");
        assert!(active[2].muted);

        // When target is None, falls back to default_source; muting default_source marks muted.
        let unlinked = vec![make_mic_stream(7, "Discord", true, false, None)];
        let live_res = collect_active_mic_entries(&unlinked, &sources, &sinks, Some(&mic_live));
        assert_eq!(live_res.len(), 1);
        assert!(!live_res[0].muted);

        let default_muted = make_device(59, "alsa_input.analog-stereo", true);
        let muted_res = collect_active_mic_entries(
            &unlinked,
            std::slice::from_ref(&default_muted),
            &sinks,
            Some(&default_muted),
        );
        assert_eq!(muted_res.len(), 1);
        assert!(muted_res[0].muted);
    }

    #[test]
    fn portal_camera_classified_as_camera_and_screen_producer_deduplicated() {
        let sample = r#"[
            {
                "id": 10,
                "type": "PipeWire:Interface:Node",
                "info": {
                    "state": "running",
                    "props": {
                        "media.class": "Stream/Input/Video",
                        "application.name": "Zen",
                        "media.name": "Webcam",
                        "pipewire.access.portal.app_id": "org.mozilla.zen",
                        "application.process.id": 4200
                    }
                }
            },
            {
                "id": 11,
                "type": "PipeWire:Interface:Node",
                "info": {
                    "state": "running",
                    "props": {
                        "media.class": "Video/Source",
                        "node.name": "shoji-screencast",
                        "node.description": "ShojiWM Screencast"
                    }
                }
            },
            {
                "id": 12,
                "type": "PipeWire:Interface:Node",
                "info": {
                    "state": "running",
                    "props": {
                        "media.class": "Stream/Input/Video",
                        "application.name": "Vesktop",
                        "media.name": "Screen Share",
                        "pipewire.access.portal.app_id": "vesktop",
                        "application.process.id": 4300
                    }
                }
            },
            {
                "id": 13,
                "type": "PipeWire:Interface:Node",
                "info": {
                    "state": "suspended",
                    "props": {
                        "media.class": "Video/Source",
                        "node.name": "v4l2_input.pci-0000_00_14.0",
                        "node.description": "Suspended Cam"
                    }
                }
            },
            {
                "id": 14,
                "type": "PipeWire:Interface:Node",
                "info": {
                    "state": "paused",
                    "props": {
                        "media.class": "Stream/Input/Video",
                        "application.name": "OBS",
                        "media.name": "Screen Capture"
                    }
                }
            }
        ]"#;

        let entries = parse_pw_dump_video(sample);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].kind, CaptureKind::Screen);
        assert_eq!(entries[0].app, "Vesktop");
        assert_eq!(entries[1].kind, CaptureKind::Camera);
        assert_eq!(entries[1].app, "Zen");
    }

    #[test]
    fn merge_video_entries_drops_generic_camera_source_when_client_pid_present() {
        let generic_source = CaptureEntry {
            kind: CaptureKind::Camera,
            app: "ASUS FHD webcam (V4L2)".to_owned(),
            detail: String::new(),
            pid: None,
            started_at: None,
            muted: false,
        };
        let v4l2_client = CaptureEntry {
            kind: CaptureKind::Camera,
            app: "vesktop".to_owned(),
            detail: "/dev/video0".to_owned(),
            pid: Some(1234),
            started_at: None,
            muted: false,
        };

        let merged = merge_video_entries(vec![generic_source.clone()], vec![v4l2_client]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].app, "vesktop");
        assert_eq!(merged[0].pid, Some(1234));

        // When no client PID is known, keep the generic hardware Video/Source row as fallback.
        let fallback = merge_video_entries(vec![generic_source], Vec::new());
        assert_eq!(fallback.len(), 1);
        assert_eq!(fallback[0].app, "ASUS FHD webcam (V4L2)");
        assert_eq!(fallback[0].pid, None);
    }
}
