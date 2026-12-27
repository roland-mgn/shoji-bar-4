//! The Live Activities of the bar: what goes on, as one pill each beside the tray. A click turns a
//! pill into its island (`liquid`, `live_activity_panel`).
//!
//! Aggregates 8 producers:
//! 1. NVIDIA RTX Awake (sysfs `runtime_status`, zero GPU wakeup) — priority 100
//! 2. AI Assistants (`Antigravity`, `Claude Code`, `Claude Desktop`, `Codex`, Web AIs) — priority 95 urgent / 82 active
//! 3. Privacy & Recording (`Screen`, `Camera`, `Microphone`) — priority 90
//! 4. The stopwatch of the clock app, while it runs — priority 78
//! 5. Now Playing (MPRIS media + cached album art + real FFT equalizer) — priority 75
//! 6. Rust builds (`cargo`, whoever starts it) — priority 94 failed / 80 active
//! 7. Downloads & Transfers (`Zen`, `Dolphin/KIO`, `Steam`, `pacman`, strict D-Bus) — priority 45
//! 8. Scriptable IPC Activities (`shoji-bar-4 msg activity ...`) — default priority 30
//!
//! All pills are equally long and only open wider for news, except the one of what is captured. As
//! many as fit sit beside the tray, with the clock staying in the middle; the rest is behind "+N".
//! Several things of one kind are a stack of cards in one pill (`pill_stack`).

use crate::ai_activities;
use crate::brand_icons::{self, Glyph};
use crate::control_center::Page;
use crate::liquid::{self, OVERFLOW};
use crate::menu::{CrystalMenuStyle, crystal_item, crystal_menu_fn};
use crate::now_playing;
use crate::panels::{LiveTarget, toggle_live_activity};
use crate::pill_stack::{self, Entry, Stack};
use crate::placement::{AnchorPoint, BarPlacement, PanelSide};
use crate::privacy;
use crate::settings::settings;
use crate::theme::{LIVE_BLUE, LIVE_FAIL, TextStyle, live_fg, live_pill_bg, live_pill_shadows};
use crate::ui::*;
use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use anti_webui::shell::{AudioStream, Notification};
use anti_webui_md3e::icons::{self, Symbol};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

const PILL_HEIGHT: f32 = ISLAND;
const VERTICAL_PILL: f32 = 40.0;
/// How long a pill is along the bar, whatever is in it.
const PILL_LENGTH: f32 = 60.0;
/// The one of the screen, the camera and the microphone: the shortest pill with only one of them,
/// and the longest with all three.
const CAPTURE_LENGTHS: [f32; 3] = [38.0, PILL_LENGTH, 82.0];
/// The boxes at the ends of a pill. Their middle is where the round end has its own.
const SLOT: f32 = 20.0;
const GAP: f32 = 6.0;
/// Kept free beside the pills, for the text of one that opens.
const PEEK_ROOM: f32 = 80.0;
/// How much further down and how much narrower each card of a stack is than the one before it.
const CARD_DROP: f32 = 1.5;
const CARD_INSET: f32 = 4.0;
const PEEK_DURATION: Duration = Duration::from_secs(4);
/// How long a pill says why a click did nothing.
const SAY_DURATION: Duration = Duration::from_millis(1800);
const PEEK_MAX_WIDTH: f32 = 190.0;
const STARTUP_PEEK_GRACE: Duration = Duration::from_millis(1500);
const STREAM_CLAIM_GRACE: Duration = Duration::from_millis(1500);
/// How long the last title stays when a player has none.
const TITLE_HOLD: Duration = Duration::from_millis(2500);
const STREAM_NEW_DEBOUNCE: Duration = Duration::from_millis(750);
const VOL_STEP: f64 = 0.02;
/// How long a middle click on a player waits for another, which would skip instead of pausing.
const CLICK_WAIT: Duration = Duration::from_millis(350);
/// A right click on what plays mutes it, or opens its menu when it is held for this long.
const MENU_HOLD: Duration = Duration::from_millis(450);
const VOL_TARGET_HOLD: Duration = Duration::from_millis(1500);

fn volume_base(pending: Option<(f64, Instant)>, reported: f64, now: Instant) -> f64 {
    match pending {
        Some((val, at)) if now.saturating_duration_since(at) < VOL_TARGET_HOLD => val,
        _ => reported,
    }
}

fn stepped_volume(base: f64, steps: i32) -> f64 {
    ((base + steps as f64 * VOL_STEP).clamp(0.0, 1.0) * 100.0).round() / 100.0
}

fn peek_open_spring() -> Spring {
    Spring::from_ratio(220.0, 0.88)
}

fn peek_close_spring() -> Spring {
    Spring::from_ratio(200.0, 0.96)
}
const BAR_TEXT: TextStyle = TextStyle {
    size: 12.5,
    line_height: 16.0,
    letter_spacing: 0.1,
    weight: 500,
};

pub const PRIORITY_GPU: u8 = 100;
pub const PRIORITY_AI_URGENT: u8 = 95;
pub const PRIORITY_PRIVACY: u8 = 90;
pub const PRIORITY_AI: u8 = 82;
/// A build that failed waits for someone, as an AI with a question does.
pub const PRIORITY_CARGO_FAILED: u8 = 94;
pub const PRIORITY_CARGO: u8 = 80;
pub const PRIORITY_STOPWATCH: u8 = 78;
pub const PRIORITY_MEDIA: u8 = 75;
pub const PRIORITY_PROGRESS: u8 = 45;
pub const PRIORITY_IPC_DEFAULT: u8 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityKind {
    Privacy,
    Ai,
    Cargo,
    Stopwatch,
    Transfers,
    Ipc,
    Media,
    Gpu,
}

#[derive(Clone, Debug, PartialEq)]
pub struct IpcActivity {
    pub id: String,
    pub title: String,
    pub trailing: String,
    pub body: String,
    pub progress: Option<u8>,
    pub accent: Option<u32>,
    pub icon: Option<String>,
    pub priority: u8,
    pub cmd: Option<String>,
    pub expires_at: Option<Instant>,
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActivitySummary {
    pub id: String,
    pub kind: ActivityKind,
    pub priority: u8,
    pub order: usize,
    pub accent: Color,
    pub label: String,
    pub session_key: String,
    pub peek_token: String,
    pub peek_text: Option<String>,
}

struct Registry {
    ipc: Signal<Vec<IpcActivity>>,
    ipc_timers: RefCell<HashMap<String, Timeout>>,
    ipc_rev: Cell<u64>,
    hidden: Signal<HashSet<(String, String)>>,
    gpu_since: Signal<Option<Instant>>,
    demo_gpu: Signal<bool>,
    last_player_title: RefCell<HashMap<String, (String, Option<Instant>)>>,
    claimed_streams: RefCell<HashMap<String, Claim>>,
    first_seen_streams: RefCell<HashMap<u32, Instant>>,
    stream_settle_rev: Signal<u64>,
    stream_settle_owner: RefCell<Option<Owner>>,
    boot_at: Instant,
    peek_enabled: Cell<bool>,
    /// The pills of each output's bar from one end to the other, also those that are islands now.
    rows: RefCell<HashMap<String, Vec<LiveTarget>>>,
}

thread_local! {
    static REG: Cell<Option<&'static Registry>> = const { Cell::new(None) };
}

fn reg() -> &'static Registry {
    REG.with(|cell| {
        if let Some(r) = cell.get() {
            return r;
        }
        let (r, _) = create_root(|| {
            let gpu_sig = crate::gpu::nvidia_active();
            let initial_since = gpu_sig.get_untracked().then(Instant::now);
            let gpu_since = signal(initial_since);
            effect(move || {
                if gpu_sig.get() {
                    if gpu_since.get_untracked().is_none() {
                        gpu_since.set(Some(Instant::now()));
                    }
                } else {
                    gpu_since.set(None);
                }
            });
            let r = Box::leak(Box::new(Registry {
                ipc: signal(Vec::new()),
                ipc_timers: RefCell::new(HashMap::new()),
                ipc_rev: Cell::new(1),
                hidden: signal(HashSet::new()),
                gpu_since,
                demo_gpu: signal(false),
                last_player_title: RefCell::new(HashMap::new()),
                claimed_streams: RefCell::new(HashMap::new()),
                first_seen_streams: RefCell::new(HashMap::new()),
                stream_settle_rev: signal(0),
                stream_settle_owner: RefCell::new(None),
                boot_at: Instant::now(),
                peek_enabled: Cell::new(true),
                rows: RefCell::default(),
            }));
            r as &'static Registry
        });
        cell.set(Some(r));
        r
    })
}

/// Ensures the registry watches GPU state and MPRIS artwork history.
pub fn install() {
    let _ = reg();
    create_root(move || {
        effect(move || {
            for p in now_playing::players() {
                crate::media_panel::remember_player_art(&p);
            }
        });
    });
    crate::browser_bridge::request_sync_media();
    pill_stack::install(stacks);
}

/// What is behind the pills that can have several things in them.
fn stacks() -> Vec<Stack> {
    let mut all = ai_activities::stacks();
    all.push(crate::transfers::stack());
    all.push(crate::cargo_builds::stack());
    all
}

/// The cards of a pill.
fn cards_of(id: &str) -> Vec<Entry> {
    let stack = match id {
        crate::transfers::PILL => Some(crate::transfers::stack()),
        crate::cargo_builds::ID => Some(crate::cargo_builds::stack()),
        _ if id.starts_with("ai:") => ai_activities::stacks().into_iter().find(|(p, _)| p == id),
        _ => None,
    };
    stack.map(|(_, entries)| entries).unwrap_or_default()
}

/// The card in front of a pill.
fn front_of(id: &str) -> Option<String> {
    match id {
        crate::transfers::PILL => crate::transfers::pill_summary().map(|p| p.front),
        crate::cargo_builds::ID => crate::cargo_builds::pill().map(|p| p.front),
        _ => {
            let slug = id.strip_prefix("ai:")?;
            ai_activities::provider_pills()
                .into_iter()
                .find(|p| p.slug == slug)
                .map(|p| p.front)
        }
    }
}

/// The island after the one of `from` in the bar of `output`, or before it if `step` is -1,
/// starting over at the ends. `None` if there is no other.
pub fn neighbor(output: &str, from: &LiveTarget, step: isize) -> Option<LiveTarget> {
    beside(reg().rows.borrow().get(output)?, from, step).cloned()
}

fn beside<'a>(row: &'a [LiveTarget], from: &LiveTarget, step: isize) -> Option<&'a LiveTarget> {
    let same = |t: &LiveTarget| match (t, from) {
        // How many it stands for may have changed.
        (LiveTarget::Overflow(_), LiveTarget::Overflow(_)) => true,
        _ => t == from,
    };
    let n = row.len() as isize;
    let at = row.iter().position(same);
    // One the bar has no room for is behind the first.
    let to = (at.unwrap_or(0) as isize + step).rem_euclid(n.max(1));
    row.get(to as usize).filter(|t| !same(t))
}

/// Ensures an accent color remains vibrant and readable on the dark pills.
pub fn ensure_contrast(c: Color) -> Color {
    let lum = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    if lum >= 0.48 {
        return c;
    }
    let t = ((0.62 - lum) / 0.62).clamp(0.0, 0.65);
    let lift = |ch: f32| ((ch + (1.0 - ch) * t).clamp(0.0, 1.0) * 255.0).round() as u32;
    rgb((lift(c.r) << 16) | (lift(c.g) << 8) | lift(c.b))
}

/// Resolves a symbolic icon name (used by IPC) to a verified Material Symbols constant.
pub fn resolve_icon(name: Option<&str>) -> &'static Symbol {
    match name.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("build" | "compile" | "cargo") => icons::BUILD,
        Some("download" | "dl") => icons::DOWNLOAD,
        Some("terminal" | "shell" | "cli") => icons::TERMINAL,
        Some("timer" | "clock") => icons::TIMER,
        Some("stopwatch") => icons::AV_TIMER,
        Some("info") => icons::INFO,
        Some("warning" | "warn" | "error" | "alert") => icons::ERROR,
        Some("check" | "done" | "ok") => icons::CHECK,
        Some("music" | "media" | "audio") => icons::MUSIC_NOTE,
        Some("gpu" | "rtx" | "memory") => icons::MEMORY,
        Some("sync" | "refresh" | "update") => icons::REPLAY,
        Some("flag") => icons::FLAG_CIRCLE,
        Some("mic") => icons::MIC,
        Some("camera" | "video") => icons::VIDEOCAM,
        Some("screen" | "record") => icons::SCREEN_SHARE,
        _ => icons::BOLT,
    }
}

/// Returns `true` when `n` is actively promoted into the Transfers pill, so
/// `notify::visible_popups` suppresses duplicate top-right toast popups.
pub fn owns_notification(n: &Notification) -> bool {
    crate::transfers::owns_notification(n)
}

/// Live IPC activity management.
pub fn set_ipc(mut spec: IpcActivity) {
    let r = reg();
    let rev = r.ipc_rev.get();
    r.ipc_rev.set(rev + 1);
    spec.revision = rev;
    let id = spec.id.clone();

    if let Some(old) = r.ipc_timers.borrow_mut().remove(&id) {
        old.cancel();
    }
    if let Some(exp) = spec.expires_at {
        let wait = exp.saturating_duration_since(Instant::now());
        let rm_id = id.clone();
        let handle = set_timeout(wait, move || {
            remove_ipc(&rm_id);
        });
        r.ipc_timers.borrow_mut().insert(id.clone(), handle);
    }

    r.ipc.update(|list| {
        if let Some(existing) = list.iter_mut().find(|a| a.id == id) {
            *existing = spec;
        } else {
            list.push(spec);
        }
    });
}

pub fn remove_ipc(id: &str) -> bool {
    let r = reg();
    if let Some(old) = r.ipc_timers.borrow_mut().remove(id) {
        old.cancel();
    }
    let mut removed = false;
    r.ipc.update(|list| {
        let before = list.len();
        list.retain(|a| a.id != id);
        removed = list.len() != before;
    });
    removed
}

pub fn clear_ipc() {
    let r = reg();
    for (_, t) in r.ipc_timers.borrow_mut().drain() {
        t.cancel();
    }
    r.ipc.set(Vec::new());
}

pub fn list_ipc() -> Vec<IpcActivity> {
    reg().ipc.get()
}

pub fn gpu_awake_since() -> Option<Instant> {
    let r = reg();
    if r.demo_gpu.get() {
        return Some(
            Instant::now()
                .checked_sub(Duration::from_secs(252))
                .unwrap_or_else(Instant::now),
        );
    }
    r.gpu_since.get()
}

/// Whether what shows is made up, for the previews.
pub(crate) fn is_demo() -> bool {
    reg().demo_gpu.get_untracked()
}

/// Session Hide management: hides only `(id, session_key)` so restarting the task reappears.
pub fn hide(id: impl Into<String>, session_key: impl Into<String>) {
    reg().hidden.update(|set| {
        set.insert((id.into(), session_key.into()));
    });
}

pub fn unhide_all() {
    reg().hidden.set(HashSet::new());
}

pub fn hidden_count() -> usize {
    let all = all_activities();
    let live_keys: HashSet<(String, String)> =
        all.into_iter().map(|a| (a.id, a.session_key)).collect();
    reg()
        .hidden
        .with(|set| set.iter().filter(|k| live_keys.contains(*k)).count())
}

pub fn counts() -> (usize, usize) {
    let all = all_activities();
    let total = all.len();
    let visible = filter_visible(&all, &reg().hidden.get()).len();
    (visible, total)
}

/// All currently active (unfiltered by session Hide) activities, sorted by priority descending.
pub fn all_activities() -> Vec<ActivitySummary> {
    let cfg = settings().with(|s| s.live_activities);
    let r = reg();
    let default_accent = rgb(LIVE_BLUE);
    let mut out = Vec::new();
    let mut order = 0usize;
    let mut push = |mut a: ActivitySummary| {
        a.order = order;
        order += 1;
        out.push(a);
    };

    // 1. AI Assistants (one pill per AI provider; urgent `needs_input` promotes to priority 95)
    if cfg.ai {
        for p in ai_activities::provider_pills() {
            let priority = if p.needs_input {
                PRIORITY_AI_URGENT
            } else {
                PRIORITY_AI
            };
            push(ActivitySummary {
                id: format!("ai:{}", p.slug),
                kind: ActivityKind::Ai,
                priority,
                order: 0,
                accent: p.accent,
                label: p.label,
                session_key: p.session_key,
                peek_token: p.peek_token,
                peek_text: p.peek_text,
            });
        }
    }

    // 2. Privacy & Recording (priority 90)
    if cfg.privacy {
        let p = privacy::state().get();
        let kind_states = privacy::active_kind_states(&p.entries);
        if let Some(&(primary_kind, _)) = kind_states.first() {
            let accent = kind_states
                .iter()
                .find(|(_, muted)| !muted)
                .map(|(k, _)| privacy::accent_for(*k))
                .unwrap_or_else(privacy::muted_color);
            let label = if kind_states.len() > 1 {
                "Capture".into()
            } else {
                primary_kind.peek_label().into()
            };
            let peek_text = p
                .last_added
                .as_ref()
                .map(|(k, app)| format!("{} · {app}", k.peek_label()))
                .or_else(|| {
                    p.entries
                        .first()
                        .map(|e| format!("{} · {}", e.kind.peek_label(), e.app))
                });
            let started_key = p
                .started_at
                .map(|s| format!("{s:?}"))
                .unwrap_or_else(|| "active".into());
            push(ActivitySummary {
                id: "privacy".into(),
                kind: ActivityKind::Privacy,
                priority: PRIORITY_PRIVACY,
                order: 0,
                accent,
                label,
                session_key: started_key,
                peek_token: format!("privacy:{}", p.add_rev),
                peek_text,
            });
        }
    }

    // Rust builds (priority 80, or 94 when one failed)
    if cfg.cargo
        && let Some(b) = crate::cargo_builds::pill()
    {
        push(ActivitySummary {
            id: crate::cargo_builds::ID.into(),
            kind: ActivityKind::Cargo,
            priority: if b.failed {
                PRIORITY_CARGO_FAILED
            } else {
                PRIORITY_CARGO
            },
            order: 0,
            accent: rgb(if b.failed {
                LIVE_FAIL
            } else {
                crate::cargo_ship::COMPILED
            }),
            label: b.label,
            session_key: b.session_key,
            peek_token: b.peek_token,
            peek_text: b.peek_text,
        });
    }

    // The stopwatch of the clock app (priority 78)
    if cfg.stopwatch
        && let Some(p) = crate::stopwatch::pill()
    {
        push(ActivitySummary {
            id: crate::stopwatch::ID.into(),
            kind: ActivityKind::Stopwatch,
            priority: PRIORITY_STOPWATCH,
            order: 0,
            accent: crate::stopwatch::accent(),
            label: "Stopwatch".into(),
            session_key: p.session_key,
            peek_token: p.peek_token,
            peek_text: Some(p.peek_text),
        });
    }

    // 3. Unified Downloads & Transfers pill (priority 45)
    if cfg.progress
        && let Some(t) = crate::transfers::pill_summary()
    {
        push(ActivitySummary {
            id: "transfers".into(),
            kind: ActivityKind::Transfers,
            priority: PRIORITY_PROGRESS,
            order: 0,
            accent: t.accent,
            label: t.label,
            session_key: t.session_key,
            peek_token: t.peek_token,
            peek_text: t.peek_text,
        });
    }

    // 4. Scriptable IPC Activities (default priority 30)
    if cfg.ipc {
        for a in r.ipc.get() {
            let accent = a
                .accent
                .map(|hex| ensure_contrast(rgb(hex)))
                .unwrap_or(default_accent);
            push(ActivitySummary {
                id: format!("ipc:{}", a.id),
                kind: ActivityKind::Ipc,
                priority: a.priority,
                order: 0,
                accent,
                label: a.title.clone(),
                session_key: format!("ipc:{}", a.id),
                peek_token: format!("ipc:{}:{}", a.id, a.title),
                peek_text: (!a.title.is_empty()).then(|| a.title.clone()),
            });
        }
    }

    // 5. Now Playing (all MPRIS players + simultaneous secondary browser audio streams, priority 50)
    if cfg.media {
        let all_players = now_playing::players();
        let active_names: HashSet<&str> = all_players.iter().map(|p| p.name.as_str()).collect();
        r.last_player_title
            .borrow_mut()
            .retain(|name, _| active_names.contains(name.as_str()));

        let mut players: Vec<(Player, String)> = Vec::new();
        for p in all_players {
            let clean = crate::media_panel::clean_media_title(&p.title);
            let effective = if !now_playing::is_placeholder(&clean) {
                r.last_player_title
                    .borrow_mut()
                    .insert(p.name.clone(), (clean.clone(), None));
                clean
            } else if p.status != PlaybackStatus::Stopped {
                // Between two songs there is no title for a moment, and the one before stays. Any
                // longer and it is a new song whose name isn't known.
                let mut last = r.last_player_title.borrow_mut();
                let held = last.get_mut(&p.name).and_then(|(title, since)| {
                    let gone = since.get_or_insert_with(Instant::now).elapsed();
                    let left = TITLE_HOLD.checked_sub(gone).filter(|d| !d.is_zero())?;
                    schedule_stream_settle(left);
                    Some(title.clone())
                });
                match held {
                    Some(title) => title,
                    None if clean.is_empty() => continue,
                    None => clean,
                }
            } else {
                r.last_player_title.borrow_mut().remove(&p.name);
                if clean.is_empty() {
                    continue;
                }
                clean
            };
            players.push((p, effective));
        }

        players.sort_by(|(a, _), (b, _)| {
            let rank = |s: PlaybackStatus| match s {
                PlaybackStatus::Playing => 0u8,
                PlaybackStatus::Paused => 1,
                PlaybackStatus::Stopped => 2,
            };
            rank(a.status)
                .cmp(&rank(b.status))
                .then(a.name.cmp(&b.name))
        });

        for (p, clean) in &players {
            let hint = crate::media_panel::media_source_hint(&now_playing::page(p));
            let accent = hint.accent.map(ensure_contrast).unwrap_or(default_accent);
            // The same song, whether the page or the tab names it.
            let song = crate::media_panel::shown_title(clean);
            let artist = p.artists.join(", ");
            let peek = short_media_peek_title(clean).map(|base| {
                if artist.is_empty() {
                    base
                } else {
                    format!("{base} — {artist}")
                }
            });
            push(ActivitySummary {
                id: format!("media:mpris:{}", p.name),
                kind: ActivityKind::Media,
                priority: PRIORITY_MEDIA,
                order: 0,
                accent,
                label: clean.clone(),
                session_key: format!("media:{}:{}", p.name, song),
                peek_token: format!("media:{}:{}", p.name, song),
                peek_text: peek,
            });
        }

        let _ = r.stream_settle_rev.get();
        let streams = audio().streams();
        let match_info: Vec<PlayerMatchInfo> = players
            .iter()
            .map(|(p, title)| PlayerMatchInfo::of(p, title.clone()))
            .collect();
        let now = Instant::now();
        let (extra_streams, next_wait) = {
            let mut claimed_map = r.claimed_streams.borrow_mut();
            let mut first_seen = r.first_seen_streams.borrow_mut();
            select_extra_media_streams_with_grace(
                &match_info,
                &streams,
                &mut claimed_map,
                &mut first_seen,
                now,
            )
        };
        if let Some(wait) = next_wait {
            schedule_stream_settle(wait);
        }
        for s in extra_streams {
            let clean = crate::media_panel::clean_media_title(&s.media_name);
            let hint = crate::media_panel::media_source_hint(&clean);
            let accent = hint.accent.map(ensure_contrast).unwrap_or(default_accent);
            push(ActivitySummary {
                id: format!("media:stream:{}", s.id),
                kind: ActivityKind::Media,
                priority: PRIORITY_MEDIA,
                order: 0,
                accent,
                label: clean.clone(),
                session_key: format!("media:stream:{}:{}", s.id, clean),
                peek_token: format!("media:stream:{}:{}", s.id, clean),
                peek_text: short_media_peek_title(&clean),
            });
        }
    }

    // 6. NVIDIA RTX Awake (priority 30)
    if cfg.gpu && (r.demo_gpu.get() || crate::gpu::nvidia_active().get()) {
        let since_key = r
            .gpu_since
            .get()
            .map(|s| format!("{s:?}"))
            .unwrap_or_else(|| "demo".into());
        push(ActivitySummary {
            id: "gpu".into(),
            kind: ActivityKind::Gpu,
            priority: PRIORITY_GPU,
            order: 0,
            accent: rgb(0x76b900),
            label: "RTX".into(),
            session_key: format!("gpu:{since_key}"),
            peek_token: format!("gpu:{since_key}"),
            peek_text: Some(format!("{} active", crate::gpu::name())),
        });
    }

    sort_activities(&mut out);
    out
}

/// Active activities after removing session-hidden entries.
pub fn visible_activities() -> Vec<ActivitySummary> {
    let all = all_activities();
    let hidden = reg().hidden.get();
    filter_visible(&all, &hidden)
}

pub fn parse_media_mpris_id(id: &str) -> Option<&str> {
    id.strip_prefix("media:mpris:")
}

pub fn parse_media_stream_id(id: &str) -> Option<u32> {
    id.strip_prefix("media:stream:")
        .and_then(|s| s.parse().ok())
}

/// Strips redundant site suffixes (`| YouTube Music`, `- YouTube`) for compact bar-pill peeks,
/// returning `None` for empty or site-only placeholder titles.
fn short_media_peek_title(clean_title: &str) -> Option<String> {
    let t = clean_title.trim();
    if now_playing::is_placeholder(t) {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    let stripped = [
        " | youtube music",
        " - youtube music",
        " - youtube",
        " | youtube",
    ]
    .iter()
    .find_map(|suffix| {
        if lower.ends_with(suffix) {
            Some(t[..t.len() - suffix.len()].trim())
        } else {
            None
        }
    })
    .unwrap_or(t);
    if now_playing::is_placeholder(stripped) {
        None
    } else {
        Some(stripped.to_owned())
    }
}

/// The sound a player was last found to have.
#[derive(Clone, Debug)]
struct Claim {
    stream: u32,
    at: Instant,
    /// What the player was called then.
    title: String,
    /// Whether a sound had that name too. Then another name is another sound.
    named: bool,
}

#[derive(Clone, Debug)]
struct PlayerMatchInfo {
    name: String,
    identity: String,
    title: String,
    /// The name of the page it is in.
    page: String,
    pid: Option<u32>,
    playing: bool,
}

impl PlayerMatchInfo {
    fn of(p: &Player, title: String) -> Self {
        Self {
            name: p.name.clone(),
            identity: p.identity.clone(),
            title,
            page: now_playing::page(p),
            pid: p.pid,
            playing: p.status == PlaybackStatus::Playing,
        }
    }

    fn is_called(&self, stream_title: &str) -> bool {
        titles_match(&self.title, stream_title) || titles_match(&self.page, stream_title)
    }

    /// Whether this could be its sound with only the name of the site on either of them.
    fn may_be_unnamed(&self, stream_title: &str) -> bool {
        now_playing::is_placeholder(stream_title) || now_playing::is_placeholder(&self.page)
    }
}

fn is_browser_app(app_name: &str) -> bool {
    let lower = app_name.trim().to_ascii_lowercase();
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
        "epiphany",
        "falkon",
        "tor browser",
    ]
    .iter()
    .any(|b| lower.contains(b))
}

fn is_generic_stream_name(app_name: &str, media_name: &str) -> bool {
    let m = crate::media_panel::normalize_media_title(media_name);
    if m.is_empty() {
        return true;
    }
    let a = app_name.trim().to_ascii_lowercase();
    if m == a {
        return true;
    }
    matches!(
        m.as_str(),
        "audiostream"
            | "audio stream"
            | "playback"
            | "playback stream"
            | "system sounds"
            | "notification"
            | "notifications"
            | "cubeb"
            | "output"
            | "sound"
            | "webaudio"
            | "webrtc"
    )
}

fn player_matches_stream_app(player: &PlayerMatchInfo, stream: &AudioStream) -> bool {
    if let (Some(ppid), Some(spid)) = (player.pid, stream.pid)
        && ppid == spid
    {
        return true;
    }
    let s_app = stream.app_name.trim().to_ascii_lowercase();
    if s_app.is_empty() {
        return false;
    }
    let p_id = player.identity.trim().to_ascii_lowercase();
    let p_name = player.name.trim().to_ascii_lowercase();
    if !p_id.is_empty() && (p_id == s_app || p_id.contains(&s_app) || s_app.contains(&p_id)) {
        return true;
    }
    if p_name.contains(&s_app) {
        return true;
    }
    if p_name.contains("firefox")
        && (s_app.contains("zen")
            || s_app.contains("firefox")
            || s_app.contains("librewolf")
            || s_app.contains("floorp"))
    {
        return true;
    }
    false
}

fn titles_match(mpris_title: &str, stream_title: &str) -> bool {
    let a = crate::media_panel::normalize_media_title(mpris_title);
    let b = crate::media_panel::normalize_media_title(stream_title);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    // MediaSession-based browsers (e.g. Chromium) may report just the track title in MPRIS while
    // PipeWire carries the full tab title with a service suffix (" - YouTube", " | YouTube Music").
    if a.chars().count() >= 3
        && let Some(rest) = b.strip_prefix(&a)
    {
        let rest = rest.trim_start();
        if rest.starts_with('-')
            || rest.starts_with('|')
            || rest.starts_with('—')
            || rest.starts_with('·')
        {
            return true;
        }
    }
    false
}

fn schedule_stream_settle(wait: Duration) {
    let r = reg();
    if r.stream_settle_owner.borrow().is_some() {
        return;
    }
    let rev = r.stream_settle_rev;
    let (_, owner) = create_root(move || {
        set_timeout(wait + Duration::from_millis(20), move || {
            let r = reg();
            r.stream_settle_owner.borrow_mut().take();
            if rev.is_alive() {
                rev.update(|v| *v = v.wrapping_add(1));
            }
        });
    });
    *r.stream_settle_owner.borrow_mut() = Some(owner);
}

fn is_self_spectrum_stream(s: &AudioStream) -> bool {
    s.pid == Some(std::process::id())
        || s.app_name.eq_ignore_ascii_case("shoji-bar-4")
        || s.media_name.to_ascii_lowercase().contains("shoji-spectrum")
}

/// The sounds of a player: what is called like it, or else the one it was found to have. A browser
/// has other tabs with sounds of their own, so nothing else of it can be meant, but any other app
/// plays only this.
fn sounds_of<'a>(
    p: &PlayerMatchInfo,
    claim: Option<&Claim>,
    streams: &'a [AudioStream],
) -> Vec<&'a AudioStream> {
    let playback: Vec<&AudioStream> = streams
        .iter()
        .filter(|s| !s.input && !is_self_spectrum_stream(s))
        .collect();
    let only = |keep: &dyn Fn(&AudioStream) -> bool| -> Vec<&'a AudioStream> {
        playback.iter().copied().filter(|s| keep(s)).collect()
    };
    let of_app = |s: &AudioStream| player_matches_stream_app(p, s);
    // One that had the player's name and has another now is another sound.
    let claimed = claim
        .filter(|c| !c.named && c.title == p.title)
        .map(|c| c.stream);
    [
        only(&|s| of_app(s) && p.is_called(&s.media_name)),
        only(&|s| p.is_called(&s.media_name)),
        only(&|s| of_app(s) && Some(s.id) == claimed),
        only(&|s| of_app(s) && s.running && !is_browser_app(&s.app_name)),
    ]
    .into_iter()
    .find(|found| !found.is_empty())
    .unwrap_or_default()
}

fn sounds(p: &Player) -> Vec<AudioStream> {
    let info = PlayerMatchInfo::of(p, crate::media_panel::clean_media_title(&p.title));
    let streams = audio().streams();
    let claims = reg().claimed_streams.borrow();
    sounds_of(&info, claims.get(&p.name), &streams)
        .into_iter()
        .cloned()
        .collect()
}

/// Whether nothing can be heard of these, or None if there are none.
fn all_muted(sounds: &[AudioStream]) -> Option<bool> {
    (!sounds.is_empty()).then(|| sounds.iter().all(|s| s.muted))
}

/// Whether a player is muted, or None while it has no sound. Which sound is whose is found out as
/// the pills are listed, so `listed` has to read that list.
fn muted_of(name: &str, listed: impl Fn() + 'static) -> Memo<Option<bool>> {
    let name = name.to_owned();
    memo(move || {
        listed();
        all_muted(&sounds(&now_playing::player(&name)?))
    })
}

/// [`muted_of`] a player for what isn't a pill.
pub(crate) fn player_muted(name: &str) -> Memo<Option<bool>> {
    let id = format!("media:mpris:{name}");
    let there = memo(move || all_activities().iter().any(|a| a.id == id));
    muted_of(name, move || {
        there.get();
    })
}

/// Mutes a player, or lets it be heard again. False if it has no sound to mute.
pub(crate) fn toggle_player_mute(p: &Player) -> bool {
    let sounds = sounds(p);
    let Some(muted) = all_muted(&sounds) else {
        return false;
    };
    for s in sounds {
        drop(s.set_muted(!muted));
    }
    true
}

/// What so many middle clicks on a player one after another ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wish {
    PlayPause,
    Next,
    Previous,
}

impl Wish {
    fn of(clicks: u32) -> Self {
        match clicks {
            0 | 1 => Self::PlayPause,
            2 => Self::Next,
            _ => Self::Previous,
        }
    }

    /// Does it, or says why it can't be done.
    fn grant(self, p: &Player) -> Result<(), &'static str> {
        match self {
            Self::PlayPause => drop(p.play_pause()),
            Self::Next if p.can_go_next => drop(p.next()),
            Self::Previous if p.can_go_previous => drop(p.previous()),
            Self::Next => return Err("No next song"),
            Self::Previous => return Err("No previous song"),
        }
        Ok(())
    }
}

/// Counts clicks that come one after another.
#[derive(Default)]
struct Clicks {
    so_far: Cell<u32>,
    wait: Cell<Option<Timeout>>,
}

impl Clicks {
    /// Calls `f` with what is asked for as soon as that is clear: three are the most there are.
    fn click(self: &Rc<Self>, f: impl FnOnce(Wish) + 'static) {
        if let Some(t) = self.wait.take() {
            t.cancel();
        }
        let n = self.so_far.get() + 1;
        if n >= 3 {
            self.so_far.set(0);
            f(Wish::of(n));
            return;
        }
        self.so_far.set(n);
        let this = self.clone();
        self.wait.set(Some(set_timeout(CLICK_WAIT, move || {
            this.wait.set(None);
            this.so_far.set(0);
            f(Wish::of(n));
        })));
    }
}

/// Deduplicates PipeWire playback streams against MPRIS players, retaining each player's previous
/// stream claim across `1500ms` song-change metadata desyncs and requiring brand-new unmatched
/// browser streams to persist for `750ms` so song transitions never spawn a ghost second pill.
fn select_extra_media_streams_with_grace<'a>(
    players: &[PlayerMatchInfo],
    streams: &'a [AudioStream],
    claimed_history: &mut HashMap<String, Claim>,
    first_seen: &mut HashMap<u32, Instant>,
    now: Instant,
) -> (Vec<&'a AudioStream>, Option<Duration>) {
    let playback: Vec<&AudioStream> = streams
        .iter()
        .filter(|s| !s.input && s.running && !is_self_spectrum_stream(s))
        .collect();
    let live_ids: HashSet<u32> = playback.iter().map(|s| s.id).collect();
    first_seen.retain(|id, _| live_ids.contains(id));
    claimed_history.retain(|p_name, _| players.iter().any(|p| p.name == *p_name));

    if playback.is_empty() {
        return (Vec::new(), None);
    }

    let mut claimed: HashSet<u32> = HashSet::new();

    for p in players {
        if p.title.is_empty() {
            continue;
        }
        let matched = playback
            .iter()
            .find(|s| {
                !claimed.contains(&s.id)
                    && player_matches_stream_app(p, s)
                    && p.is_called(&s.media_name)
            })
            .or_else(|| {
                playback
                    .iter()
                    .find(|s| !claimed.contains(&s.id) && p.is_called(&s.media_name))
            })
            .or_else(|| {
                // Grace hold: if this player recently owned a still-running stream, keep it claimed
                // during transient MPRIS vs PipeWire track-change title desynchronization.
                if let Some(c) = claimed_history.get(&p.name)
                    && now.saturating_duration_since(c.at) <= STREAM_CLAIM_GRACE
                    && !claimed.contains(&c.stream)
                {
                    return playback
                        .iter()
                        .find(|s| s.id == c.stream && player_matches_stream_app(p, s));
                }
                None
            })
            .or_else(|| {
                let mut same_app = playback.iter().filter(|s| {
                    !claimed.contains(&s.id)
                        && player_matches_stream_app(p, s)
                        && (!is_browser_app(&s.app_name)
                            || is_generic_stream_name(&s.app_name, &s.media_name)
                            || p.may_be_unnamed(&s.media_name))
                });
                let first = same_app.next()?;
                if same_app.next().is_none() {
                    Some(first)
                } else {
                    None
                }
            })
            .or_else(|| {
                // A player built into another page has a sound with a name of its own. What plays
                // must be heard, so if there is just one sound it is that one, unless the player's
                // own is known and only silent now.
                let mut same_app = playback
                    .iter()
                    .filter(|s| !claimed.contains(&s.id) && player_matches_stream_app(p, s));
                let only = same_app.next()?;
                let silent = streams
                    .iter()
                    .any(|s| !s.input && !s.running && p.is_called(&s.media_name));
                if same_app.next().is_some() || silent {
                    return None;
                }
                match claimed_history.get(&p.name).filter(|c| c.title == p.title) {
                    Some(c) if c.named => None,
                    Some(c) if c.stream == only.id => Some(only),
                    _ => p.playing.then_some(only),
                }
            });

        if let Some(s) = matched {
            claimed.insert(s.id);
            let named = p.is_called(&s.media_name)
                || claimed_history
                    .get(&p.name)
                    .is_some_and(|c| c.named && c.title == p.title);
            let claim = Claim {
                stream: s.id,
                at: now,
                title: p.title.clone(),
                named,
            };
            claimed_history.insert(p.name.clone(), claim);
        }
    }

    let mut extra = Vec::new();
    let mut soonest_wait: Option<Duration> = None;
    for s in playback {
        if claimed.contains(&s.id)
            || is_generic_stream_name(&s.app_name, &s.media_name)
            || !(is_browser_app(&s.app_name)
                || players.iter().any(|p| player_matches_stream_app(p, s)))
        {
            continue;
        }
        let born = *first_seen.entry(s.id).or_insert(now);
        let age = now.saturating_duration_since(born);
        if age < STREAM_NEW_DEBOUNCE {
            let rem = STREAM_NEW_DEBOUNCE - age;
            soonest_wait = Some(soonest_wait.map_or(rem, |cur| cur.min(rem)));
            continue;
        }
        extra.push(s);
    }
    extra.sort_by_key(|s| s.id);
    (extra, soonest_wait)
}

/// What stays once everything had its time to settle.
#[cfg(test)]
fn select_extra_media_streams<'a>(
    players: &[PlayerMatchInfo],
    streams: &'a [AudioStream],
) -> Vec<&'a AudioStream> {
    let (t0, mut seen) = (Instant::now(), HashMap::new());
    let mut at = |t| {
        select_extra_media_streams_with_grace(players, streams, &mut HashMap::new(), &mut seen, t).0
    };
    at(t0);
    at(t0 + Duration::from_secs(10))
}

fn sort_activities(items: &mut [ActivitySummary]) {
    items.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.order.cmp(&b.order)));
}

fn filter_visible(
    items: &[ActivitySummary],
    hidden: &HashSet<(String, String)>,
) -> Vec<ActivitySummary> {
    items
        .iter()
        .filter(|a| !hidden.contains(&(a.id.clone(), a.session_key.clone())))
        .cloned()
        .collect()
}

/// How many pills there are places for in `room`.
fn places_in(room: f32) -> usize {
    (((room - PEEK_ROOM + GAP) / (PILL_LENGTH + GAP)) as usize).clamp(1, 6)
}

/// How many of `n` pills show in so many places, and how many wait behind the "+N" in the first.
fn split(n: usize, places: usize) -> (usize, usize) {
    if n <= places {
        (n, 0)
    } else {
        (places - 1, n + 1 - places)
    }
}

/// Seeds deterministic demo activities for headless `preview --demo-activities`.
pub(crate) fn install_preview_demo() {
    let r = reg();
    r.peek_enabled.set(false);
    privacy::seed_preview_demo();
    ai_activities::install_preview_demo();
    crate::transfers::install_preview_demo();
    crate::cargo_builds::install_preview_demo();
    crate::stopwatch::install_preview_demo();
    set_ipc(IpcActivity {
        id: "build".into(),
        title: "ShojiWM release".into(),
        trailing: "68%".into(),
        body: "Compiling shoji-bar-4 (thin LTO)".into(),
        progress: Some(68),
        accent: Some(0x38bdf8),
        icon: Some("build".into()),
        priority: PRIORITY_IPC_DEFAULT,
        cmd: None,
        expires_at: None,
        revision: 1,
    });
    r.demo_gpu.set(true);
}

/// Every pill there is, however many fit in a bar, for `preview pills`.
pub(crate) fn all_pills(output: Output, at: BarPlacement) -> Div {
    let visible = memo(visible_activities);
    let ids = memo(move || visible.with(|v| v.iter().map(|a| a.id.clone()).collect::<Vec<_>>()));
    let room = memo(|| PEEK_MAX_WIDTH);
    let row = div().flex().gap(GAP).p(8.0_f32);
    let row = if at.is_vertical() {
        row.flex_col()
    } else {
        row.flex_row()
    };
    row.child(for_each(
        move || ids.get(),
        Clone::clone,
        move |id| activity_pill(output.clone(), at, id, visible, room),
    ))
}

/// The pills of the bar.
pub fn bar_cluster(output: Output, at: BarPlacement, available_width: Memo<f32>) -> Div {
    let vertical = at.is_vertical();
    let visible = memo(visible_activities);

    // Prune stale session-hide keys when an activity ends so restarting it later reappears.
    effect(move || {
        let all = all_activities();
        let live: HashSet<(String, String)> =
            all.into_iter().map(|a| (a.id, a.session_key)).collect();
        let r = reg();
        let needs_prune = r
            .hidden
            .with_untracked(|set| set.iter().any(|k| !live.contains(k)));
        if needs_prune {
            r.hidden.update(|set| set.retain(|k| live.contains(k)));
        }
    });

    let places = memo(move || {
        if vertical {
            3
        } else {
            places_in(available_width.get())
        }
    });
    let shares = memo(move || split(visible.with(|v| v.len()), places.get()));
    let inline_cap = memo(move || shares.get().0);
    let overflow_count = memo(move || shares.get().1);
    let inline_ids = memo(move || {
        let take = inline_cap.get();
        visible.with(|v| {
            v.iter()
                .take(take)
                .map(|a| a.id.clone())
                .collect::<Vec<_>>()
        })
    });
    let row_of = output.name.clone();
    effect(move || {
        let more = (overflow_count.get() > 0).then(|| LiveTarget::Overflow(inline_cap.get()));
        let shown = inline_ids.get().into_iter().map(LiveTarget::Activity);
        let row = more.into_iter().chain(shown).collect();
        reg().rows.borrow_mut().insert(row_of.clone(), row);
    });

    let peek_max_w = memo(move || {
        let (inline, over) = shares.get();
        let pills = inline + usize::from(over > 0);
        let taken = pills as f32 * (PILL_LENGTH + GAP) - GAP;
        // The one of what is captured may be longer than the others.
        let more = length_of("privacy").get() - PILL_LENGTH;
        let more = if inline_ids.with(|l| l.iter().any(|id| id == "privacy")) {
            more.max(0.0)
        } else {
            0.0
        };
        (available_width.get() - taken - more).clamp(40.0, PEEK_MAX_WIDTH)
    });

    // All the room there is, with the pills at its end. A box around only them would itself move
    // when one goes, and their moves, which are measured in it, would start at the wrong place.
    let mut cluster = div().flex().items_center().justify_end().gap(GAP).flex_1();
    cluster = if vertical {
        cluster.flex_col().min_h(0.0)
    } else {
        cluster.flex_row().min_w(0.0)
    };

    // Less the one that is an island now: the others take its place, and make room for it again.
    let name = output.name.clone();
    let pills = memo(move || {
        let more = (overflow_count.get() > 0).then(|| OVERFLOW.to_owned());
        more.into_iter()
            .chain(inline_ids.get())
            .filter(|id| !liquid::is_away(&name, id))
            .collect::<Vec<_>>()
    });
    cluster.child(
        for_each(
            move || pills.get(),
            |id| id.clone(),
            move |id| {
                if id == OVERFLOW {
                    overflow_pill(output.clone(), at, overflow_count, inline_cap)
                } else {
                    activity_pill(output.clone(), at, id, visible, peek_max_w)
                }
            },
        )
        .enter(|s| s.opacity(0.0_f32).scale(0.65_f32))
        .exit(|s| s.opacity(0.0_f32).scale(0.65_f32))
        // Short, as the others only move up once it is gone.
        .transition(apple_fluid(130))
        .moves(apple_fluid(290)),
    )
}

/// How a pill's cards move: the one in front comes forward and fades, the one behind it takes its
/// place, and a new one is seen at the back.
#[derive(Clone)]
struct Cards {
    /// How many are seen behind the front one.
    behind: Memo<usize>,
    /// 0 to 1 as the second becomes the first, as the first goes, and as the last appears.
    come: Animated<f32>,
    go: Animated<f32>,
    back: Animated<f32>,
    /// The one that goes, and what tells it from the one before.
    leaving: Signal<Option<(u64, String)>>,
}

impl Cards {
    /// Follows which card of `pill` is in front.
    fn of(pill: String) -> Self {
        let id = pill.clone();
        let cards = memo(move || cards_of(&id));
        let front = memo(move || front_of(&pill));
        let this = Self {
            behind: memo(move || cards.with(|c| c.len().saturating_sub(1).min(2))),
            come: animated(1.0),
            go: animated(1.0),
            back: animated(1.0),
            leaving: signal(None),
        };
        let (last, turns) = (RefCell::new(None::<String>), Cell::new(0u64));
        let it = this.clone();
        effect(move || {
            let now = front.get();
            let before = last.replace(now.clone());
            let (Some(before), Some(now)) = (before, now) else {
                return;
            };
            if before == now {
                return;
            }
            // One that is over has nothing left to show.
            let there = untrack(|| cards.with(|c| c.iter().any(|e| e.id == before)));
            let turn = turns.get() + 1;
            turns.set(turn);
            it.come.set(0.0);
            it.come.to(1.0, Transition::ms(200).ease_out());
            it.back.set(0.0);
            it.back.to(1.0, Transition::ms(90).ease_out());
            if there {
                it.go.set(0.0);
                it.leaving.set(Some((turn, before)));
                it.go.to(1.0, Transition::ms(160).ease_out());
                let leaving = it.leaving;
                set_timeout(Duration::from_millis(180), move || {
                    if leaving.is_alive()
                        && leaving.with_untracked(|l| l.as_ref().is_some_and(|l| l.0 == turn))
                    {
                        leaving.set(None);
                    }
                });
            }
        });
        this
    }

    /// The edge of the card behind the front one, or of the one behind that.
    fn edge(&self, i: usize, radius: f32) -> Div {
        let Self {
            behind, come, back, ..
        } = self.clone();
        div()
            .absolute()
            .top(0.0_f32)
            .bottom(0.0_f32)
            .rounded(radius)
            .pointer_events_none()
            .dyn_style(move |s| {
                let n = behind.get();
                if i > n {
                    return s.opacity(0.0_f32);
                }
                // It comes from the place behind its own.
                let at = i as f32 + 1.0 - come.get();
                let s = s
                    .left(CARD_INSET * at)
                    .right(CARD_INSET * at)
                    .translate_y(CARD_DROP * at)
                    // The same glass as the pill's, with a rim that tells them apart.
                    .bg(rgb(if i == 1 { 0x1c222d } else { 0x151a23 }))
                    .shadows(vec![BoxShadow {
                        spread: 1.0,
                        color: Color::WHITE.with_alpha(if i == 1 { 0.20 } else { 0.13 }),
                        inset: true,
                        ..Default::default()
                    }]);
                if i == n { s.opacity(back.get()) } else { s }
            })
    }
}

/// How all pills look. One whose drop is still on its way back has its place but doesn't show.
fn pill_look(
    output: &Output,
    at: BarPlacement,
    id: &str,
    here: NodeRef,
    pill: Div,
    cards: Option<Cards>,
) -> Div {
    liquid::register_pill(output, at, id, here);
    let vertical = at.is_vertical();
    let (name, id) = (output.name.clone(), id.to_owned());
    let landing = memo({
        let (name, id) = (name.clone(), id.clone());
        move || liquid::is_landing(&name, &id)
    });
    let away = memo({
        let id = id.clone();
        move || liquid::is_away(&name, &id)
    });
    let gone = memo(move || away.get() || landing.get());
    let glass = |s: Style| {
        s.bg(live_pill_bg())
            .shadows(live_pill_shadows())
            .text_color(live_fg())
    };
    let pill = pressable(pill.node_ref(here).dyn_style(glass), |_| live_fg());
    let shown = match cards {
        None => div().child(pill),
        Some(cards) => {
            let (come, go, leaving) = (cards.come, cards.go, cards.leaving);
            div()
                .relative()
                .child(cards.edge(2, round(vertical)))
                .child(cards.edge(1, round(vertical)))
                .child(div().child(pill).dyn_style(move |s| {
                    let left = 1.0 - come.get();
                    if left < 0.001 {
                        return s;
                    }
                    s.translate_y((CARD_DROP + 0.8) * left)
                        .scale(1.0 - 0.055 * left)
                }))
                .child(for_each(
                    move || leaving.get().into_iter().collect::<Vec<_>>(),
                    Clone::clone,
                    move |(_, card)| {
                        div()
                            .absolute()
                            .inset(0.0)
                            .rounded(round(vertical))
                            .pointer_events_none()
                            .child(face_of(&id, vertical, Some(card)))
                            .dyn_style(glass)
                            .dyn_style(move |s| {
                                let k = go.get();
                                s.opacity(1.0 - k).scale(1.0 + 0.05 * k)
                            })
                    },
                ))
        }
    };
    div()
        .flex_none()
        // Hidden in here and not on the outer box: how the list fades its rows out goes over what
        // the outer one says, and a pill on its way out would show, sliding away.
        .child(shown.dyn_style(move |s| if gone.get() { s.opacity(0.0_f32) } else { s }))
        .dyn_style(move |s| {
            // On its way out of the list, but its drop has taken its place already.
            if away.get() { s.absolute() } else { s }
        })
}

/// The radius of a pill's ends.
pub(crate) fn round(vertical: bool) -> f32 {
    let thick = if vertical { VERTICAL_PILL } else { PILL_HEIGHT };
    thick / 2.0
}

/// What a pill shows, for the drop that comes from it or goes back to it.
pub fn face(id: &str, vertical: bool) -> Div {
    if id == OVERFLOW {
        return div();
    }
    face_of(id, vertical, None)
}

/// What a pill shows with `card` in front, or with the one that is.
fn face_of(id: &str, vertical: bool, card: Option<String>) -> Div {
    let of = id.to_owned();
    let summary = memo(move || visible_activities().into_iter().find(|a| a.id == of));
    compact_body(id.to_owned(), vertical, summary, card)
}

/// Something at each end of a pill, as far from it as from the long sides.
pub(crate) fn ends(vertical: bool, first: Div, last: Div) -> Div {
    let slot = || {
        div()
            .absolute()
            .flex()
            .items_center()
            .justify_center()
            .pointer_events_none()
    };
    let (first, last) = (slot().child(first), slot().child(last));
    let to_edge = round(vertical) - SLOT / 2.0;
    let (first, last) = if vertical {
        let wide = |d: Div| d.left(0.0_f32).right(0.0_f32).h(SLOT);
        (wide(first).top(to_edge), wide(last).bottom(to_edge))
    } else {
        let high = |d: Div| d.top(0.0_f32).bottom(0.0_f32);
        (
            high(first).left(to_edge).w(SLOT),
            // What is wider than the slot grows inwards.
            high(last).right(to_edge).min_w(SLOT).px(2.0_f32),
        )
    };
    div().size_full().relative().child(first).child(last)
}

/// What is in the middle of a pill that has only that.
fn middle(inside: impl IntoView) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(inside)
}

/// The most characters of a value, which are as small as that needs.
const VALUE_CHARS: usize = 5;

fn cut_value(says: &str) -> String {
    let says = says.trim();
    if says.chars().count() <= VALUE_CHARS {
        return says.to_owned();
    }
    let head: String = says.chars().take(VALUE_CHARS - 1).collect();
    format!("{}…", head.trim_end())
}

fn value_size(chars: usize, vertical: bool) -> f32 {
    let size = match chars {
        0..=2 => 12.5,
        3 => 12.0,
        4 => 11.0,
        _ => 10.0,
    };
    if vertical { size - 0.5 } else { size }
}

/// The value at the end of a pill, small enough to fit.
pub(crate) fn value(vertical: bool, f: impl Fn() -> String + 'static) -> Div {
    let says = memo(move || cut_value(&f()));
    let size = memo(move || value_size(says.with(|s| s.chars().count()), vertical));
    div().flex_none().child(dyn_view(move || {
        let style = TextStyle {
            size: size.get(),
            ..BAR_TEXT
        };
        txt(style, move || says.get())
    }))
}

/// How long something has been going on, short enough for a pill: "<1m", "42m", "1h04", "3d".
fn short_time(d: Duration) -> String {
    let m = d.as_secs() / 60;
    match m {
        0 => "<1m".into(),
        1..=59 => format!("{m}m"),
        60..=599 => format!("{}h{:02}", m / 60, m % 60),
        600..=2879 => format!("{}h", m / 60),
        _ => format!("{}d", m / 1440),
    }
}

/// [`value`] of the time since `since`.
fn time_value(vertical: bool, since: impl Fn() -> Option<Instant> + 'static) -> Div {
    let tick = every(Duration::from_secs(20));
    value(vertical, move || {
        tick.get();
        since().map(|t| short_time(t.elapsed())).unwrap_or_default()
    })
}

/// How long a pill is that shows this.
fn length_of(id: &str) -> Memo<f32> {
    let capture = id == "privacy";
    memo(move || {
        if !capture {
            return PILL_LENGTH;
        }
        let n = privacy::state().with(|s| privacy::active_kind_states(&s.entries).len());
        CAPTURE_LENGTHS[n.clamp(1, 3) - 1]
    })
}

fn overflow_pill(
    output: Output,
    at: BarPlacement,
    count: Memo<usize>,
    inline_cap: Memo<usize>,
) -> Div {
    let here = node_ref();
    let clicked = output.clone();
    let pill = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .cursor(CursorIcon::Pointer)
        .on_click(move |e| {
            e.stop_propagation();
            open_from(
                &clicked,
                LiveTarget::Overflow(untrack(|| inline_cap.get())),
                here,
            );
        });
    let pill = if at.is_vertical() {
        pill.w(VERTICAL_PILL).h(PILL_LENGTH)
    } else {
        pill.h(PILL_HEIGHT).w(PILL_LENGTH)
    }
    .rounded(round(at.is_vertical()));
    let pill = pill.child(txt(BAR_TEXT, move || format!("+{}", count.get())));
    pill_look(&output, at, OVERFLOW, here, pill, None)
}

/// Opens an island, or closes it, from the pill `here`.
fn open_from(output: &Output, target: LiveTarget, here: NodeRef) {
    if let Some(r) = here.logical_rect() {
        toggle_live_activity(
            output,
            target,
            AnchorPoint {
                x: r.x + r.width / 2.0,
                y: r.y + r.height / 2.0,
            },
        );
    }
}

/// Mutes what a pill plays, or lets it be heard again. False if there is nothing to mute.
fn toggle_mute(id: &str) -> bool {
    if let Some(name) = parse_media_mpris_id(id) {
        return now_playing::player(name).is_some_and(|p| toggle_player_mute(&p));
    }
    let sound = parse_media_stream_id(id)
        .and_then(|id| audio().streams().into_iter().find(|s| s.id == id));
    if let Some(s) = &sound {
        drop(s.set_muted(!s.muted));
    }
    sound.is_some()
}

/// Opens the island of what plays now, or closes it (`msg toggle media`).
pub fn toggle_player(output: &str) -> Result<(), String> {
    let playing = all_activities()
        .into_iter()
        .find(|a| parse_media_mpris_id(&a.id).is_some())
        .ok_or("nothing is playing")?;
    let target = LiveTarget::Activity(playing.id);
    if crate::panels::is_live_target_open(output, &target) {
        crate::panels::close();
    } else {
        crate::panels::open_live_activity(output, target, None);
    }
    Ok(())
}

fn sized_icon_tinted(
    symbol: &'static Symbol,
    size: f32,
    color: impl Fn() -> Color + Copy + 'static,
) -> Div {
    anti_webui_md3e::components::sized_icon(symbol, size).dyn_style(move |s| s.text_color(color()))
}

fn activity_pill(
    output: Output,
    at: BarPlacement,
    id: String,
    visible: Memo<Vec<ActivitySummary>>,
    peek_max_w: Memo<f32>,
) -> Div {
    let vertical = at.is_vertical();
    let id_memo = id.clone();
    let summary = memo(move || visible.with(|list| list.iter().find(|a| a.id == id_memo).cloned()));
    let menu_open = signal(false);
    let here = node_ref();

    // Smooth event-driven peek state (horizontal bar only; hovering does NOT expand pills).
    let peek_w = animated(0.0f32);
    let peek_target_w = signal(0.0f32);
    let peeking = signal(false);
    let pending_measure = Rc::new(Cell::new(false));
    let peek_label = signal(
        untrack(|| summary.with(|s| s.as_ref().and_then(|s| s.peek_text.clone())))
            .unwrap_or_default(),
    );
    let last_token: RefCell<Option<String>> = RefCell::new(None);
    let peek_owner: Rc<Cell<Option<Owner>>> = Rc::new(Cell::new(None));
    {
        let peek_owner = peek_owner.clone();
        on_cleanup(move || {
            if let Some(o) = peek_owner.take() {
                o.dispose();
            }
        });
    }

    let show_peek_text = {
        let pending_measure = pending_measure.clone();
        move |label: String| {
            let changed = untrack(|| peek_label.get()) != label;
            peek_label.set(label);
            peeking.set(true);
            if changed {
                // Wait for `on_resized` to measure the new label width before springing so song
                // switches smoothly morph between widths without blinking at the old width.
                // Also schedule a `request_frame` fallback in case the new text has the exact same
                // clamped width and `on_resized` does not fire.
                pending_measure.set(true);
                let pm = pending_measure.clone();
                request_frame(move |_| {
                    if pm.replace(false) && peeking.is_alive() && untrack(|| peeking.get()) {
                        let w = untrack(|| peek_target_w.get());
                        let max_w = untrack(|| peek_max_w.get());
                        if w > 1.0 {
                            peek_w.spring_to(w.min(max_w), peek_open_spring());
                        }
                    }
                });
            } else {
                let w = untrack(|| peek_target_w.get());
                let max_w = untrack(|| peek_max_w.get());
                if w > 1.0 {
                    peek_w.spring_to(w.min(max_w), peek_open_spring());
                }
            }
        }
    };

    let arm_peek = {
        let peek_owner = peek_owner.clone();
        let show_peek_text = show_peek_text.clone();
        move |label: String, hold: Duration| {
            show_peek_text(label);
            if let Some(o) = peek_owner.take() {
                o.dispose();
            }
            let (_, owner) = create_root(move || {
                set_timeout(hold, move || {
                    if peeking.is_alive() {
                        peeking.set(false);
                        peek_w.spring_to(0.0, peek_close_spring());
                    }
                });
            });
            peek_owner.set(Some(owner));
        }
    };

    if !vertical {
        let (name_peek, id_peek) = (output.name.clone(), id.clone());
        let arm_peek = arm_peek.clone();
        effect(move || {
            let Some(s) = summary.get() else {
                return;
            };
            let prev = last_token.replace(Some(s.peek_token.clone()));
            let can_peek = reg().peek_enabled.get();
            // Back from being an island: it is not new.
            let back = prev.is_none() && untrack(|| liquid::is_landing(&name_peek, &id_peek));
            // Someone looks at it who only goes through the cards.
            if !can_peek || back || pill_stack::just_turned(&id_peek) {
                return;
            }
            let is_new_after_boot = prev.is_none() && reg().boot_at.elapsed() >= STARTUP_PEEK_GRACE;
            let token_changed = prev.as_deref().is_some_and(|p| p != s.peek_token);
            if (is_new_after_boot || token_changed)
                && let Some(label) = s.peek_text.filter(|t| !t.trim().is_empty())
            {
                arm_peek(label, PEEK_DURATION);
            }
        });
    }

    let id_click = id.clone();
    let output_click = output.clone();
    let id_aux = id.clone();
    let summary_menu = summary;
    let output_menu = output.clone();

    let ctx_menu = crystal_menu_fn(
        move || menu_open.get(),
        move || menu_open.set(false),
        move || {
            let Some(s) = untrack(|| summary_menu.get()) else {
                return Vec::new();
            };
            let mut primary_group = Vec::new();
            let hide_id = s.id.clone();
            let hide_key = s.session_key.clone();
            primary_group.push(
                crystal_item("Hide")
                    .icon(icons::VISIBILITY_OFF)
                    .on_click(move || hide(hide_id.clone(), hide_key.clone())),
            );
            match s.kind {
                ActivityKind::Media => {
                    if let Some(player_name) = parse_media_mpris_id(&s.id) {
                        let jump_name = player_name.to_owned();
                        primary_group.push(
                            crystal_item("Jump to tab")
                                .icon(icons::ARROW_FORWARD)
                                .on_click(move || {
                                    if let Some(p) = now_playing::player(&jump_name) {
                                        crate::browser_bridge::focus_media_player(&p);
                                    }
                                }),
                        );
                        let play_name = player_name.to_owned();
                        primary_group.push(
                            crystal_item("Play / Pause")
                                .icon(icons::PLAY_ARROW)
                                .on_click(move || {
                                    if let Some(p) = now_playing::player(&play_name) {
                                        drop(p.play_pause());
                                    }
                                }),
                        );
                        let muted = now_playing::player(player_name)
                            .and_then(|p| all_muted(&sounds(&p)));
                        if let Some(muted) = muted {
                            let player_name = player_name.to_owned();
                            primary_group.push(
                                crystal_item(if muted { "Unmute" } else { "Mute" })
                                    .icon(if muted {
                                        icons::VOLUME_UP
                                    } else {
                                        icons::VOLUME_OFF
                                    })
                                    .on_click(move || {
                                        if let Some(p) = now_playing::player(&player_name) {
                                            toggle_player_mute(&p);
                                        }
                                    }),
                            );
                        }
                    } else if let Some(stream_id) = parse_media_stream_id(&s.id) {
                        primary_group.push(
                            crystal_item("Jump to tab")
                                .icon(icons::ARROW_FORWARD)
                                .on_click(move || {
                                    if let Some(st) =
                                        audio().streams().into_iter().find(|st| st.id == stream_id)
                                    {
                                        crate::browser_bridge::focus_media_stream(&st);
                                    }
                                }),
                        );
                        let muted = audio()
                            .streams()
                            .into_iter()
                            .find(|st| st.id == stream_id)
                            .is_some_and(|st| st.muted);
                        primary_group.push(
                            crystal_item(if muted { "Unmute tab" } else { "Mute tab" })
                                .icon(if muted {
                                    icons::VOLUME_UP
                                } else {
                                    icons::VOLUME_OFF
                                })
                                .on_click(move || {
                                    if let Some(st) =
                                        audio().streams().into_iter().find(|st| st.id == stream_id)
                                    {
                                        drop(st.set_muted(!st.muted));
                                    }
                                }),
                        );
                    }
                }
                ActivityKind::Ai => {
                    if let Some(slug) = s.id.strip_prefix("ai:") {
                        let slug_jump = slug.to_owned();
                        primary_group.push(
                            crystal_item("Jump to window")
                                .icon(icons::OPEN_IN_NEW)
                                .on_click(move || {
                                    ai_activities::focus_provider(&slug_jump);
                                }),
                        );
                        let slug_rm = slug.to_owned();
                        primary_group.push(crystal_item("Dismiss").icon(icons::CLOSE).on_click(
                            move || {
                                ai_activities::remove_provider(&slug_rm);
                            },
                        ));
                    }
                }
                ActivityKind::Privacy => {
                    if audio().default_source().is_some() {
                        primary_group.push(
                            crystal_item("Toggle mic mute")
                                .icon(icons::MIC_OFF)
                                .on_click(|| {
                                    if let Some(src) = audio().default_source() {
                                        drop(src.set_muted(!src.muted));
                                    }
                                }),
                        );
                    }
                }
                ActivityKind::Transfers => {
                    if let Some(ts) = crate::transfers::pill_summary() {
                        if ts.has_pausable {
                            let all_paused = ts.has_paused && ts.active_count > 0;
                            if all_paused {
                                primary_group.push(
                                    crystal_item("Resume all")
                                        .icon(icons::PLAY_ARROW)
                                        .on_click(crate::transfers::resume_all),
                                );
                            } else {
                                primary_group.push(
                                    crystal_item("Pause all")
                                        .icon(icons::PAUSE)
                                        .on_click(crate::transfers::pause_all),
                                );
                            }
                        }
                        if ts.has_completed {
                            primary_group.push(
                                crystal_item("Clear finished")
                                    .icon(icons::CLEAR_ALL)
                                    .on_click(crate::transfers::clear_finished),
                            );
                        }
                    }
                }
                ActivityKind::Ipc => {
                    if let Some(ipc_id) = s.id.strip_prefix("ipc:") {
                        let ipc_id = ipc_id.to_owned();
                        primary_group.push(crystal_item("Dismiss").icon(icons::CLOSE).on_click(
                            move || {
                                remove_ipc(&ipc_id);
                            },
                        ));
                    }
                }
                ActivityKind::Gpu | ActivityKind::Cargo | ActivityKind::Stopwatch => {}
            }

            let mut meta_group = Vec::new();
            let hidden = hidden_count();
            if hidden > 0 {
                let label = if hidden == 1 {
                    "Show 1 hidden".to_owned()
                } else {
                    format!("Show {hidden} hidden")
                };
                meta_group.push(
                    crystal_item(label)
                        .icon(icons::VISIBILITY)
                        .on_click(unhide_all),
                );
            }
            let out_name = output_menu.name.clone();
            meta_group.push(
                crystal_item("Live Activities settings…")
                    .icon(icons::SETTINGS)
                    .on_click(move || {
                        crate::control_center::open_at_output(&out_name, Page::Settings);
                    }),
            );
            vec![primary_group, meta_group]
        },
        CrystalMenuStyle::new().placement(match at.side() {
            PanelSide::Below => Placement::BelowCenter,
            PanelSide::Left => Placement::RightStart,
            PanelSide::Right => Placement::LeftStart,
        }),
    );

    let vol_number = signal(0_i32);
    let vol_shown = signal(false);
    let vol_fade = animated(0.0_f32);
    let vol_target: Rc<Cell<Option<(f64, Instant)>>> = Rc::new(Cell::new(None));
    let scroll_acc = Rc::new(Cell::new(0.0_f32));
    let vol_owner: Rc<Cell<Option<Owner>>> = Rc::new(Cell::new(None));
    {
        let vol_owner = vol_owner.clone();
        on_cleanup(move || {
            if let Some(o) = vol_owner.take() {
                o.dispose();
            }
        });
    }
    let show_volume = {
        let vol_owner = vol_owner.clone();
        move |pct: i32| {
            vol_number.set(pct.clamp(0, 100));
            vol_shown.set(true);
            vol_fade.spring_to(1.0, peek_open_spring());
            if let Some(o) = vol_owner.take() {
                o.dispose();
            }
            let (_, owner) = create_root(move || {
                set_timeout(Duration::from_millis(1100), move || {
                    if vol_shown.is_alive() {
                        vol_shown.set(false);
                        vol_fade.spring_to(0.0, peek_close_spring());
                    }
                });
            });
            vol_owner.set(Some(owner));
        }
    };

    let base = length_of(&id);
    // Only what is captured has a length that changes, as something is added.
    let length = follow(move || base.get(), emphasized(240));
    // What has a middle stays in it while the pill opens beside it.
    let has_middle = id == "privacy" || id == crate::cargo_builds::ID;
    let shows = div()
        .absolute()
        .top(0.0_f32)
        .left(0.0_f32)
        .child(compact_body(id.clone(), vertical, summary, None))
        .dyn_style(move |s| {
            let s = s.opacity(1.0 - vol_fade.get().clamp(0.0, 1.0));
            if vertical {
                s.w(VERTICAL_PILL).h(length.get())
            } else if has_middle {
                s.w(length.get()).h(PILL_HEIGHT)
            } else {
                s.right(0.0_f32).h(PILL_HEIGHT)
            }
        });
    let volume = div()
        .absolute()
        .inset(0.0)
        .flex()
        .items_center()
        .justify_center()
        .pointer_events_none()
        .dyn_style(move |s| s.opacity(vol_fade.get().clamp(0.0, 1.0)))
        .child(
            txt(BAR_TEXT, move || vol_number.get().to_string())
                .dyn_style(|s| s.text_color(live_fg())),
        );

    let peek_slot = if vertical {
        div()
    } else {
        // Measure the label inside an unconstrained `.absolute().left(0)` box so Taffy reports its
        // true intrinsic text width even while the outer `peek_slot` is collapsed at `w = 0.0`.
        div()
            .absolute()
            .top(0.0_f32)
            .h(PILL_HEIGHT)
            .overflow_hidden()
            .pointer_events_none()
            .dyn_style(move |s| {
                let w = peek_w.get().max(0.0);
                // After the icon, with the value still at the end.
                let from = if has_middle { length.get() - 9.0 } else { 25.0 };
                s.left(from).w(w).opacity((w / 24.0).clamp(0.0, 1.0))
            })
            .child(
                div()
                    .absolute()
                    .top(0.0)
                    .bottom(0.0)
                    .left(0.0)
                    .flex()
                    .flex_row()
                    .items_center()
                    .pl(5.0_f32)
                    .pr(5.0_f32)
                    .dyn_style(move |s| s.max_w(peek_max_w.get()))
                    .overflow_hidden()
                    .child(
                        txt(BAR_TEXT, move || peek_label.get())
                            .overflow_hidden()
                            .dyn_style(|s| s.text_color(live_fg())),
                    )
                    .on_resized(move |w, _| {
                        let clamped = w.min(untrack(|| peek_max_w.get()));
                        peek_target_w.set(clamped);
                        pending_measure.set(false);
                        if untrack(|| peeking.get()) && clamped > 1.0 {
                            peek_w.spring_to(clamped, peek_open_spring());
                        }
                    }),
            )
    };

    let id_scroll = id.clone();
    let plays = parse_media_mpris_id(&id).is_some() || parse_media_stream_id(&id).is_some();
    let clicks = Rc::new(Clicks::default());
    // The menu that opens if the right button stays down, and whether it was let go before that.
    let hold: Rc<Cell<Option<Timeout>>> = Rc::default();
    let tapped: Rc<Cell<bool>> = Rc::default();
    let (hold_down, tapped_down, tapped_aux) = (hold.clone(), tapped.clone(), tapped.clone());
    let say_aux = move |why: &str| {
        if !vertical && peeking.is_alive() {
            arm_peek(why.to_owned(), SAY_DURATION);
        }
    };
    let scale = output.scale.max(1.0);
    let vol_target_scroll = vol_target.clone();
    let scroll_acc_scroll = scroll_acc.clone();
    let pill = div()
        .relative()
        .flex_none()
        .rounded(round(vertical))
        .cursor(CursorIcon::Pointer)
        .on_scroll(move |e| {
            let unit = if matches!(e.source, ScrollSource::Wheel) {
                48.0 * scale
            } else {
                20.0 * scale
            };
            if e.delta_y == 0.0 {
                return;
            }
            let mut acc = scroll_acc_scroll.get();
            if acc != 0.0 && acc.signum() != e.delta_y.signum() {
                acc = 0.0;
            }
            acc += e.delta_y / unit;
            let n = acc.trunc();
            acc -= n;
            scroll_acc_scroll.set(acc);
            if n == 0.0 {
                return;
            }
            let steps = -(n as i32);
            let now = Instant::now();
            if let Some(player_name) = parse_media_mpris_id(&id_scroll) {
                if let Some(p) = now_playing::player(player_name) {
                    let mut chosen = sounds(&p);
                    if chosen.is_empty() {
                        let info = PlayerMatchInfo::of(&p, String::new());
                        chosen = audio().streams();
                        chosen.retain(|s| {
                            !s.input
                                && s.running
                                && !is_self_spectrum_stream(s)
                                && player_matches_stream_app(&info, s)
                        });
                    }
                    let next = if let Some(first) = chosen.first() {
                        let base = volume_base(vol_target_scroll.get(), first.volume.min(1.0), now);
                        let next = stepped_volume(base, steps);
                        for s in chosen {
                            drop(s.set_volume(next));
                        }
                        next
                    } else if let Some(v) = p.volume {
                        let base = volume_base(vol_target_scroll.get(), v, now);
                        let next = stepped_volume(base, steps);
                        drop(p.set_volume(next));
                        next
                    } else {
                        return;
                    };
                    vol_target_scroll.set(Some((next, now)));
                    show_volume((next * 100.0).round() as i32);
                }
            } else if let Some(stream_id) = parse_media_stream_id(&id_scroll)
                && let Some(st) = audio().streams().into_iter().find(|st| st.id == stream_id)
            {
                let base = volume_base(vol_target_scroll.get(), st.volume.min(1.0), now);
                let next = stepped_volume(base, steps);
                drop(st.set_volume(next));
                vol_target_scroll.set(Some((next, now)));
                show_volume((next * 100.0).round() as i32);
            }
        })
        .on_click(move |e| {
            e.stop_propagation();
            open_from(&output_click, LiveTarget::Activity(id_click.clone()), here);
        })
        .on_aux_click(move |e| {
            if e.button == Some(PointerButton::Secondary) {
                if tapped_aux.replace(false) && !toggle_mute(&id_aux) {
                    say_aux("No sound to mute");
                }
                return;
            }
            if e.button != Some(PointerButton::Middle) {
                return;
            }
            if let Some(player_name) = parse_media_mpris_id(&id_aux) {
                let (player_name, say) = (player_name.to_owned(), say_aux.clone());
                clicks.click(move |wish| {
                    if let Some(p) = now_playing::player(&player_name)
                        && let Err(why) = wish.grant(&p)
                    {
                        say(why);
                    }
                });
            } else if id_aux == "privacy" {
                if let Some(src) = audio().default_source() {
                    drop(src.set_muted(!src.muted));
                }
            } else if let Some(front) = untrack(|| front_of(&id_aux)) {
                pill_stack::turn(&id_aux, &untrack(|| cards_of(&id_aux)), &front);
            }
        })
        .on_pointer_down(move |e| {
            if e.button != Some(PointerButton::Secondary) {
                return;
            }
            if !plays {
                menu_open.set(true);
                return;
            }
            tapped_down.set(false);
            let hold = hold_down.clone();
            hold_down.set(Some(set_timeout(MENU_HOLD, move || {
                hold.set(None);
                if menu_open.is_alive() {
                    menu_open.set(true);
                }
            })));
        })
        // Also when it is let go somewhere else, which is no click.
        .on_pointer_up(move |e| {
            if e.button == Some(PointerButton::Secondary)
                && let Some(t) = hold.take()
            {
                t.cancel();
                tapped.set(true);
            }
        });

    let pill = pill
        .child(shows)
        .child(volume)
        .child(peek_slot)
        .child(ctx_menu)
        .dyn_style(move |s| {
            if vertical {
                s.w(VERTICAL_PILL).h(length.get())
            } else {
                s.h(PILL_HEIGHT).w(length.get() + peek_w.get().max(0.0))
            }
        });

    let cards = Cards::of(id.clone());
    pill_look(&output, at, &id, here, pill, Some(cards))
}

/// `node` comes and goes softly while it `asks` for an answer.
pub(crate) fn breathing(node: Div, asks: impl Fn() -> bool + Copy + 'static) -> Div {
    let time = clock_at(24, asks);
    div().flex_none().child(node).dyn_style(move |s| {
        if asks() {
            s.opacity(0.74 + 0.26 * (time.get() * 3.4).cos())
        } else {
            s
        }
    })
}

/// A glyph of a pill, in a color.
fn mark(glyph: Glyph, size: f32, color: impl Fn() -> Color + 'static) -> Div {
    glyph.view(size).dyn_style(move |s| s.text_color(color()))
}

/// What is in a pill, which it fills. Of a stack it is `card`, or else the one in front.
fn compact_body(
    id: String,
    vertical: bool,
    summary: Memo<Option<ActivitySummary>>,
    card: Option<String>,
) -> Div {
    let accent = move || {
        summary
            .with(|s| s.as_ref().map(|a| a.accent))
            .unwrap_or(rgb(LIVE_BLUE))
    };

    if let Some(player_name) = parse_media_mpris_id(&id) {
        let muted = muted_of(player_name, move || summary.with(|_| ()));
        let muted = memo(move || muted.get() == Some(true));
        let player_name = player_name.to_owned();
        let current = memo(move || now_playing::player(&player_name));
        let playing = memo(move || {
            current.with(|p| {
                p.as_ref()
                    .is_some_and(|p| p.status == PlaybackStatus::Playing)
            })
        });
        let art = crate::media_panel::artwork_for(memo(move || {
            current.with(|p| p.as_ref().and_then(crate::media_panel::art_query_for))
        }));
        let colors = crate::aura::cover_colors(art, accent);
        return ends(
            vertical,
            crate::media_panel::cover(art, SLOT, SLOT / 2.0),
            sound_mark(playing, muted, move || colors.with(|c| c.accent)),
        );
    }

    if let Some(stream_id) = parse_media_stream_id(&id) {
        let a = audio();
        let stream = memo(move || a.streams().into_iter().find(|s| s.id == stream_id));
        let playing = memo(move || stream.with(|s| s.as_ref().is_some_and(|s| s.running)));
        let muted = memo(move || stream.with(|s| s.as_ref().is_some_and(|s| s.muted)));
        let art = crate::media_panel::artwork_for(memo(move || {
            stream.with(|s| {
                s.as_ref()
                    .and_then(|s| crate::media_panel::art_query_for_title(&s.media_name))
            })
        }));
        let colors = crate::aura::cover_colors(art, accent);
        return ends(
            vertical,
            crate::media_panel::cover(art, SLOT, SLOT / 2.0),
            sound_mark(playing, muted, move || colors.with(|c| c.accent)),
        );
    }

    if let Some(slug) = id.strip_prefix("ai:") {
        let slug = slug.to_owned();
        let glyph = ai_activities::AiProvider::from_slug(&slug).glyph();
        let info = memo(move || match &card {
            Some(card) => ai_activities::pill_with(&slug, card),
            None => ai_activities::provider_pills()
                .into_iter()
                .find(|p| p.slug == slug),
        });
        #[derive(Clone, PartialEq)]
        enum Says {
            Asks,
            Done,
            Steps,
            Time,
        }
        let says = memo(move || {
            info.with(|p| match p {
                Some(p) if p.asks => Says::Asks,
                Some(p) if p.done => Says::Done,
                Some(p) if p.steps.is_some() => Says::Steps,
                _ => Says::Time,
            })
        });
        let last = dyn_view(move || match says.get() {
            Says::Asks => value(vertical, || "?".into()),
            Says::Done => mark(brand_icons::CHECK, 14.0, accent),
            Says::Steps => value(vertical, move || {
                info.with(|p| p.as_ref().and_then(|p| p.steps.clone()))
                    .unwrap_or_default()
            }),
            Says::Time => time_value(vertical, move || info.with(|p| p.as_ref().map(|p| p.since))),
        });
        return ends(
            vertical,
            breathing(mark(glyph, 16.0, accent), move || {
                says.with(|s| *s == Says::Asks)
            }),
            div().child(last).dyn_style(move |s| s.text_color(accent())),
        );
    }

    if id == crate::cargo_builds::ID {
        return crate::cargo_builds::compact(vertical, card);
    }

    if id == crate::stopwatch::ID {
        return crate::stopwatch::compact(vertical);
    }

    if id == "privacy" {
        let state = privacy::state();
        let kinds = memo(move || state.with(|s| privacy::active_kind_states(&s.entries)));
        return middle(dyn_view(move || {
            let icons_row = div().flex().items_center().flex_none().gap(7.0_f32);
            let mut icons_row = if vertical {
                icons_row.flex_col()
            } else {
                icons_row.flex_row()
            };
            for (kind, muted) in kinds.get() {
                let glyph = crate::live_activity_panel::capture_glyph(kind);
                icons_row = icons_row.child(mark(glyph, 15.0, move || {
                    if muted {
                        privacy::muted_color()
                    } else {
                        privacy::accent_for(kind)
                    }
                }));
            }
            icons_row
        }));
    }

    if id == crate::transfers::PILL {
        let ts = memo(move || match &card {
            Some(card) => crate::transfers::pill_with(Some(card)),
            None => crate::transfers::pill_summary(),
        });
        let eats = memo(move || ts.with(|t| t.as_ref().is_some_and(|t| t.pacman.is_some())));
        let glyph = memo(move || {
            ts.with(|t| t.as_ref().map(|t| t.glyph))
                .unwrap_or(brand_icons::ARROW_DOWN)
        });
        return ends(
            vertical,
            div().child(dyn_view(move || {
                if eats.get() {
                    crate::live_graphs::pacman(true, move || {
                        ts.with(|t| t.as_ref().and_then(|t| t.pacman))
                    })
                } else {
                    mark(glyph.get(), 15.0, move || {
                        ts.with(|t| t.as_ref().map(|t| t.accent))
                            .unwrap_or(rgb(LIVE_BLUE))
                    })
                }
            })),
            value(vertical, move || {
                ts.with(|t| t.as_ref().map(|t| t.compact_text.clone()))
                    .unwrap_or_default()
            }),
        );
    }

    if let Some(ipc_id) = id.strip_prefix("ipc:") {
        let ipc_id = ipc_id.to_owned();
        let activity = memo(move || {
            reg()
                .ipc
                .with(|l| l.iter().find(|a| a.id == ipc_id).cloned())
        });
        let icon = memo(move || activity.with(|a| a.as_ref().and_then(|a| a.icon.clone())));
        return ends(
            vertical,
            div().child(dyn_view(move || {
                sized_icon_tinted(resolve_icon(icon.get().as_deref()), 15.0, accent)
            })),
            value(vertical, move || {
                activity.with(|a| {
                    let Some(a) = a else {
                        return String::new();
                    };
                    if !a.trailing.is_empty() {
                        a.trailing.clone()
                    } else if let Some(p) = a.progress {
                        format!("{p}%")
                    } else {
                        a.title.clone()
                    }
                })
            }),
        );
    }

    ends(
        vertical,
        mark(brand_icons::NVIDIA, 17.0, || rgb(0x8fd63f)),
        time_value(vertical, gpu_awake_since),
    )
}

/// Four bars that follow the music that really plays.
/// The equalizer of what plays, or a speaker crossed out in its place while that is muted: bars
/// that only lie still would look like a pause.
fn sound_mark(
    playing: Memo<bool>,
    muted: Memo<bool>,
    accent: impl Fn() -> Color + Copy + 'static,
) -> Div {
    let heard = memo(move || playing.get() && !muted.get());
    let off = follow(
        move || if muted.get() { 1.0f32 } else { 0.0 },
        Spring::from_ratio(420.0, 0.72),
    );
    div()
        .relative()
        .flex_none()
        .child(equalizer(heard, accent).dyn_style(move |s| {
            let k = off.get().clamp(0.0, 1.0);
            s.opacity(1.0 - k).scale(1.0 - 0.4 * k)
        }))
        .child(
            div()
                .absolute()
                .inset(-2.0)
                .flex()
                .items_center()
                .justify_center()
                .child(mark(crate::brand_icons::MUTED, 17.0, || rgb(LIVE_FAIL)))
                .dyn_style(move |s| {
                    let k = off.get();
                    s.opacity(k.clamp(0.0, 1.0)).scale(0.6 + 0.4 * k.max(0.0))
                }),
        )
}

fn equalizer(playing: Memo<bool>, accent: impl Fn() -> Color + Copy + 'static) -> Div {
    let live_bands = crate::spectrum::bands();
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(2.0_f32)
        .h(13.0)
        .flex_none();
    for i in 0..4 {
        let bar_h = follow(
            move || {
                if playing.get() {
                    let b = live_bands.get()[i].clamp(0.0, 1.0);
                    2.5 + 10.5 * b
                } else {
                    2.5
                }
            },
            Spring::from_ratio(380.0, 0.78),
        );
        row = row.child(
            div()
                .w(2.5)
                .rounded(1.25_f32)
                .dyn_style(move |s| s.h(bar_h.get().clamp(2.5, 13.0)).bg(accent())),
        );
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy(id: &str, priority: u8, order: usize, session_key: &str) -> ActivitySummary {
        ActivitySummary {
            id: id.into(),
            kind: ActivityKind::Ipc,
            priority,
            order,
            accent: rgb(0xffffff),
            label: id.into(),
            session_key: session_key.into(),
            peek_token: id.into(),
            peek_text: None,
        }
    }

    #[test]
    fn sorts_by_priority_then_insertion_order() {
        let mut items = vec![
            dummy("ipc:1", PRIORITY_IPC_DEFAULT, 0, "i1"),
            dummy("transfers", PRIORITY_PROGRESS, 1, "tr1"),
            dummy("media", PRIORITY_MEDIA, 2, "m"),
            dummy("ai:claude-code", PRIORITY_AI, 3, "a1"),
            dummy("privacy", PRIORITY_PRIVACY, 4, "p"),
            dummy("ai:antigravity", PRIORITY_AI_URGENT, 5, "a2"),
            dummy("gpu", PRIORITY_GPU, 6, "g"),
        ];
        sort_activities(&mut items);
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "gpu",
                "ai:antigravity",
                "privacy",
                "ai:claude-code",
                "media",
                "transfers",
                "ipc:1"
            ]
        );
    }

    #[test]
    fn as_many_pills_as_fit_and_the_rest_behind_one() {
        assert_eq!(split(2, 3), (2, 0));
        assert_eq!(split(3, 3), (3, 0));
        // Never one pill that stands for a single other one.
        assert_eq!(split(4, 3), (2, 2));
        assert_eq!(split(5, 1), (0, 5));
        assert_eq!(places_in(1050.0), 6);
        assert_eq!(places_in(393.0), 4);
        assert_eq!(places_in(60.0), 1);
        for room in (160..900).map(|w| w as f32) {
            let taken = places_in(room) as f32 * (PILL_LENGTH + GAP) - GAP;
            assert!(
                taken + PEEK_ROOM - GAP <= room + 0.01,
                "no room to open at {room}"
            );
        }
    }

    #[test]
    fn values_are_cut_to_what_fits() {
        assert_eq!(cut_value("12/40"), "12/40");
        assert_eq!(cut_value(" 68% "), "68%");
        assert_eq!(cut_value("ShojiWM release"), "Shoj…");
        assert!(value_size(3, false) > value_size(5, false));
        let of = |m: u64| short_time(Duration::from_secs(m * 60));
        let all = [of(0), of(42), of(64), of(599), of(600), of(4320)];
        assert_eq!(all, ["<1m", "42m", "1h04", "9h59", "10h", "3d"]);
    }

    #[test]
    fn islands_follow_each_other_in_a_ring() {
        let a = |id: &str| LiveTarget::Activity(id.into());
        let row = [LiveTarget::Overflow(2), a("gpu"), a("transfers")];
        assert_eq!(beside(&row, &a("gpu"), 1), Some(&a("transfers")));
        assert_eq!(beside(&row, &a("transfers"), 1), Some(&row[0]));
        assert_eq!(
            beside(&row, &LiveTarget::Overflow(3), -1),
            Some(&a("transfers"))
        );
        assert_eq!(beside(&row[1..2], &a("gpu"), 1), None);
        assert_eq!(beside(&[], &a("gpu"), 1), None);
    }

    #[test]
    fn session_hide_only_hides_matching_session_key() {
        let items = vec![
            dummy("media", PRIORITY_MEDIA, 0, "song-1"),
            dummy("ai:codex", PRIORITY_AI, 1, "c1"),
        ];
        let mut hidden = HashSet::new();
        hidden.insert(("media".into(), "song-1".into()));
        let visible = filter_visible(&items, &hidden);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, "ai:codex");

        // Next song has a new session key and reappears automatically.
        let next = vec![dummy("media", PRIORITY_MEDIA, 0, "song-2")];
        assert_eq!(filter_visible(&next, &hidden).len(), 1);
    }

    #[test]
    fn song_change_title_desync_does_not_spawn_ghost_second_pill() {
        let t0 = Instant::now();
        let mut claimed = HashMap::new();
        let mut first_seen = HashMap::new();
        let players_old = vec![PlayerMatchInfo {
            name: "org.mpris.MediaPlayer2.firefox.instance_1_1".into(),
            identity: "Mozilla zen".into(),
            title: "Song A | YouTube Music".into(),
            page: "Song A | YouTube Music".into(),
            pid: Some(42),
            playing: true,
        }];
        let streams_old = vec![make_stream(
            99,
            "Zen",
            "Song A | YouTube Music",
            Some(42),
            true,
            false,
            false,
        )];
        let (extra0, wait0) = select_extra_media_streams_with_grace(
            &players_old,
            &streams_old,
            &mut claimed,
            &mut first_seen,
            t0,
        );
        assert!(extra0.is_empty());
        assert!(wait0.is_none());

        // 300ms later PipeWire updated to Song B while MPRIS still says Song A -> stays claimed.
        let streams_desync = vec![make_stream(
            99,
            "Zen",
            "Song B | YouTube Music",
            Some(42),
            true,
            false,
            false,
        )];
        let (extra1, wait1) = select_extra_media_streams_with_grace(
            &players_old,
            &streams_desync,
            &mut claimed,
            &mut first_seen,
            t0 + Duration::from_millis(300),
        );
        assert!(extra1.is_empty());
        assert!(wait1.is_none());

        // Even a brand-new unmatched stream is suppressed until 750ms persistence.
        let streams_new = vec![
            make_stream(
                99,
                "Zen",
                "Song A | YouTube Music",
                Some(42),
                true,
                false,
                false,
            ),
            make_stream(
                100,
                "Zen",
                "Second Video - YouTube",
                Some(42),
                true,
                false,
                false,
            ),
        ];
        let (extra2, wait2) = select_extra_media_streams_with_grace(
            &players_old,
            &streams_new,
            &mut claimed,
            &mut first_seen,
            t0 + Duration::from_millis(400),
        );
        assert!(extra2.is_empty());
        assert!(wait2.is_some());

        let (extra3, wait3) = select_extra_media_streams_with_grace(
            &players_old,
            &streams_new,
            &mut claimed,
            &mut first_seen,
            t0 + Duration::from_millis(1200),
        );
        assert_eq!(extra3.len(), 1);
        assert_eq!(extra3[0].id, 100);
        assert!(wait3.is_none());
    }

    /// Zen on 23 December 2026, with a song started from YouTube Music's first page: neither the
    /// player nor its sound had the song's name, and the bar still knew the song before.
    #[test]
    fn a_song_from_the_first_page_is_one_pill() {
        let player = |title: &str| PlayerMatchInfo {
            name: "org.mpris.MediaPlayer2.firefox.instance_1_92".into(),
            identity: "Mozilla zen".into(),
            title: title.into(),
            page: "YouTube Music".into(),
            pid: Some(11873),
            playing: true,
        };
        let stream = |id, name: &str| make_stream(id, "Zen", name, Some(11873), true, false, false);
        let one = [stream(78, "YouTube Music")];
        for title in ["The song before", "The new song", "YouTube Music"] {
            assert!(
                select_extra_media_streams(&[player(title)], &one).is_empty(),
                "{title}"
            );
        }
        // The tab has its name again before the player does.
        let named = [stream(78, "The new song | YouTube Music")];
        assert!(select_extra_media_streams(&[player("YouTube Music")], &named).is_empty());
        // A second tab with sound is still a pill of its own.
        let two = [
            stream(78, "YouTube Music"),
            stream(90, "Some Video - YouTube"),
        ];
        let extra = select_extra_media_streams(&[player("The new song")], &two);
        assert_eq!(extra.iter().map(|s| s.id).collect::<Vec<_>>(), [90]);
    }

    /// Zen on 24 December 2026, with a YouTube player built into the player lab.
    #[test]
    fn a_player_built_into_another_page_is_one_pill() {
        let player = |title: &str, page: &str, playing| PlayerMatchInfo {
            name: "org.mpris.MediaPlayer2.firefox.instance_1_130".into(),
            identity: "Mozilla zen".into(),
            title: title.into(),
            page: page.into(),
            pid: Some(18912),
            playing,
        };
        let stream = |id, name: &str, running| {
            make_stream(id, "Zen", name, Some(18912), running, false, false)
        };
        let ids = |s: Vec<&AudioStream>| s.iter().map(|s| s.id).collect::<Vec<_>>();
        let (song, other) = ("K/DA - FIRESTARTER - YouTube", "Some Video - YouTube");

        // The add-on told both names: also with a second tab it is clear which sound it is.
        let told = [player("FIRESTARTER", song, true)];
        let two = [stream(83, song, true), stream(90, other, true)];
        assert_eq!(ids(select_extra_media_streams(&told, &two)), [90]);

        // It told nothing: a single sound can only be that of what plays, two can be anything.
        let untold = [player("Player lab", "Player lab", true)];
        assert!(select_extra_media_streams(&untold, &two[..1]).is_empty());
        assert_eq!(ids(select_extra_media_streams(&untold, &two)), [83, 90]);
        // What is paused has no sound, so this one is of another tab.
        let paused = [player("Player lab", "Player lab", false)];
        assert_eq!(ids(select_extra_media_streams(&paused, &two[..1])), [83]);

        let t0 = Instant::now();
        let at = |players: &[PlayerMatchInfo], streams: &[AudioStream], known: &mut _, secs| {
            let (now, mut seen) = (t0 + Duration::from_secs(secs), HashMap::new());
            seen.extend(streams.iter().map(|s| (s.id, t0)));
            ids(select_extra_media_streams_with_grace(players, streams, known, &mut seen, now).0)
        };
        // Zen lets the sound run on for a while after a pause. It stays the same one.
        let mut known = HashMap::new();
        assert!(at(&untold, &two[..1], &mut known, 10).is_empty());
        assert!(at(&paused, &two[..1], &mut known, 20).is_empty());
        // A player whose own sound was heard, and is gone as its tab is muted, takes no other.
        let muted = [player("Song A - YouTube", "Song A - YouTube", true)];
        let mut known = HashMap::new();
        let own = [
            stream(99, "Song A - YouTube", true),
            stream(90, other, true),
        ];
        assert_eq!(at(&muted, &own, &mut known, 10), [90]);
        assert_eq!(at(&muted, &own[1..], &mut known, 20), [90]);
        assert_eq!(at(&muted, &own[1..], &mut known, 30), [90]);
    }

    fn make_stream(
        id: u32,
        app: &str,
        media: &str,
        pid: Option<u32>,
        running: bool,
        muted: bool,
        input: bool,
    ) -> AudioStream {
        AudioStream {
            id,
            app_name: app.into(),
            media_name: media.into(),
            icon_name: String::new(),
            binary: String::new(),
            role: String::new(),
            volume: 1.0,
            muted,
            input,
            running,
            pid,
            target: Some(1),
        }
    }

    #[test]
    fn zen_youtube_and_youtube_music_simultaneous_emits_second_pill() {
        let players = vec![PlayerMatchInfo {
            name: "org.mpris.MediaPlayer2.firefox.instance_1_244".into(),
            identity: "Mozilla zen".into(),
            title: "(1637) SteamOS Is Free Now… - YouTube".into(),
            page: "(1637) SteamOS Is Free Now… - YouTube".into(),
            pid: Some(30732),
            playing: true,
        }];
        let streams = vec![
            make_stream(
                79,
                "Zen",
                "ユーエンミー - You & Me | YouTube Music",
                Some(30732),
                true,
                false,
                false,
            ),
            make_stream(
                83,
                "Zen",
                "(1638) SteamOS Is Free Now… - YouTube",
                Some(30732),
                true,
                false,
                false,
            ),
        ];
        let extra = select_extra_media_streams(&players, &streams);
        assert_eq!(extra.len(), 1);
        assert_eq!(extra[0].id, 79);
    }

    #[test]
    fn two_identical_youtube_tabs_still_emits_second_stream() {
        let players = vec![PlayerMatchInfo {
            name: "org.mpris.MediaPlayer2.firefox.instance_1_244".into(),
            identity: "Mozilla zen".into(),
            title: "Same Video - YouTube".into(),
            page: "Same Video - YouTube".into(),
            pid: Some(30732),
            playing: true,
        }];
        let streams = vec![
            make_stream(
                79,
                "Zen",
                "Same Video - YouTube",
                Some(30732),
                true,
                false,
                false,
            ),
            make_stream(
                83,
                "Zen",
                "Same Video - YouTube",
                Some(30732),
                true,
                false,
                false,
            ),
        ];
        let extra = select_extra_media_streams(&players, &streams);
        assert_eq!(extra.len(), 1);
        assert_eq!(extra[0].id, 83);
    }

    #[test]
    fn native_mpris_and_non_browser_streams_are_not_duplicated() {
        let players = vec![PlayerMatchInfo {
            name: "org.mpris.MediaPlayer2.spotify".into(),
            identity: "Spotify".into(),
            title: "Song Title".into(),
            page: "Song Title".into(),
            pid: Some(500),
            playing: true,
        }];
        let streams = vec![
            make_stream(10, "Spotify", "Spotify", Some(500), true, false, false),
            make_stream(11, "Steam", "Game Audio", Some(600), true, false, false),
            make_stream(
                12,
                "Zen",
                "Paused Video - YouTube",
                Some(700),
                false,
                false,
                false,
            ),
            make_stream(13, "Zen", "Mic Input", Some(700), true, false, true),
            make_stream(
                14,
                "Zen",
                "Muted Music | YouTube Music",
                Some(700),
                true,
                true,
                false,
            ),
        ];
        let extra = select_extra_media_streams(&players, &streams);
        assert_eq!(extra.len(), 1);
        assert_eq!(extra[0].id, 14);
    }

    #[test]
    fn muting_or_pausing_main_browser_tab_keeps_secondary_tab_pill() {
        // Main Zen MPRIS tab is muted/paused so its PipeWire stream corks/closes, leaving only the
        // secondary YouTube tab running. The secondary tab must NOT be claimed by the main MPRIS slot.
        let players = vec![PlayerMatchInfo {
            name: "org.mpris.MediaPlayer2.firefox.instance_1_244".into(),
            identity: "Mozilla zen".into(),
            title: "EYE/花たん(cover) | YouTube Music".into(),
            page: "EYE/花たん(cover) | YouTube Music".into(),
            pid: Some(30732),
            playing: true,
        }];
        let streams = vec![
            make_stream(
                79,
                "Zen",
                "EYE/花たん(cover) | YouTube Music",
                Some(30732),
                false,
                false,
                false,
            ),
            make_stream(
                83,
                "Zen",
                "(1637) SteamOS Is Free Now… - YouTube",
                Some(30732),
                true,
                false,
                false,
            ),
        ];
        let extra = select_extra_media_streams(&players, &streams);
        assert_eq!(extra.len(), 1);
        assert_eq!(extra[0].id, 83);

        // MediaSession short title still deduplicates its matching tab without stealing another.
        assert!(titles_match("Usseewa", "Usseewa | YouTube Music"));
        assert!(!titles_match(
            "EYE/花たん(cover) | YouTube Music",
            "SteamOS - YouTube"
        ));
    }

    #[test]
    fn muting_a_player_leaves_the_other_tabs_alone() {
        let zen = |title: &str| PlayerMatchInfo {
            name: "org.mpris.MediaPlayer2.firefox.instance_1_244".into(),
            identity: "Mozilla zen".into(),
            title: title.into(),
            page: title.into(),
            pid: Some(30732),
            playing: true,
        };
        let sound = |id, title: &str, running, muted| {
            make_stream(id, "Zen", title, Some(30732), running, muted, false)
        };
        let claim = |stream, title: &str, named| Claim {
            stream,
            at: Instant::now(),
            title: title.into(),
            named,
        };
        let ids = |p: &PlayerMatchInfo, c: Option<&Claim>, s: &[AudioStream]| {
            sounds_of(p, c, s).iter().map(|s| s.id).collect::<Vec<_>>()
        };
        let song = zen("Shut Down | YouTube Music");
        let own = sound(79, "Shut Down | YouTube Music", true, true);
        let other = sound(83, "SteamOS Is Free Now - YouTube", true, false);

        // Its own is found by its name, also when it is muted or paused.
        assert_eq!(ids(&song, None, &[own.clone(), other.clone()]), [79]);
        let paused = sound(79, "Shut Down | YouTube Music", false, false);
        assert_eq!(ids(&song, None, &[paused, other.clone()]), [79]);
        // Without it, the sound of another tab is not taken for it.
        assert!(ids(&song, None, &[other.clone()]).is_empty());
        let had = claim(83, "Shut Down | YouTube Music", true);
        assert!(ids(&song, Some(&had), &[other.clone()]).is_empty());
        // A player built into a page has a sound called something else, which it was found to have.
        let found = claim(83, "Shut Down | YouTube Music", false);
        assert_eq!(ids(&song, Some(&found), &[other.clone()]), [83]);
        // An app that is no browser plays only this.
        let app = PlayerMatchInfo {
            name: "org.mpris.MediaPlayer2.spotify".into(),
            identity: "Spotify".into(),
            pid: None,
            ..zen("Marmalade")
        };
        let its = make_stream(90, "Spotify", "audio-src", None, true, false, false);
        assert_eq!(ids(&app, None, &[its, other.clone()]), [90]);

        assert_eq!(all_muted(&[]), None);
        assert_eq!(all_muted(std::slice::from_ref(&own)), Some(true));
        assert_eq!(all_muted(&[own, other]), Some(false));
    }

    #[test]
    fn middle_clicks_pause_go_on_and_go_back() {
        assert_eq!(Wish::of(1), Wish::PlayPause);
        assert_eq!(Wish::of(2), Wish::Next);
        assert_eq!(Wish::of(3), Wish::Previous);

        // The third is the last there can be, so nothing waits after it.
        let clicks = Rc::new(Clicks::default());
        let asked = Rc::new(RefCell::new(Vec::new()));
        for _ in 0..3 {
            let asked = asked.clone();
            clicks.click(move |w| asked.borrow_mut().push(w));
        }
        assert_eq!(*asked.borrow(), [Wish::Previous]);
        assert_eq!(clicks.so_far.get(), 0);
        assert!(clicks.wait.take().is_none());
        // One more starts over, and waits.
        clicks.click(|_| {});
        assert_eq!(clicks.so_far.get(), 1);
        assert_eq!(asked.borrow().len(), 1);
        assert!(clicks.wait.take().is_some());
    }

    #[test]
    fn strips_youtube_suffixes_and_ignores_placeholders_in_peek_text() {
        assert_eq!(
            short_media_peek_title("EYE/花たん(cover) | YouTube Music").as_deref(),
            Some("EYE/花たん(cover)")
        );
        assert_eq!(
            short_media_peek_title("SteamOS Is Free Now… - YouTube").as_deref(),
            Some("SteamOS Is Free Now…")
        );
        assert_eq!(short_media_peek_title("YouTube Music"), None);
        assert_eq!(short_media_peek_title("YouTube"), None);
        assert_eq!(short_media_peek_title("   "), None);
    }

    #[test]
    fn volume_helpers_step_and_hold_target() {
        assert_eq!(stepped_volume(1.0, -1), 0.98);
        assert_eq!(stepped_volume(0.0, -1), 0.0);
        assert_eq!(stepped_volume(0.97, 2), 1.0);
        assert_eq!(stepped_volume(0.5, 3), 0.56);

        let t0 = Instant::now();
        assert_eq!(
            volume_base(Some((0.84, t0)), 1.0, t0 + Duration::from_millis(500)),
            0.84
        );
        assert_eq!(
            volume_base(Some((0.84, t0)), 1.0, t0 + VOL_TARGET_HOLD),
            1.0
        );
        assert_eq!(volume_base(None, 0.72, t0), 0.72);
    }
}
