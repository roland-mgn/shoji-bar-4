//! Unified Downloads & Transfers Live Activity store.
//!
//! Aggregates 5 real-world progress sources into a single Deep Obsidian `"Transfers"` pill:
//! 1. **Zen Browser downloads** (via `browser_bridge` + `plasma-browser-integration`)
//! 2. **Dolphin & KDE KIO file jobs** (via `AntiWebUI`'s `org.kde.kuiserver` `JobServer`)
//! 3. **Steam downloads & updates** (via `steam_watch`'s zero-idle `inotify` watcher)
//! 4. **Official `pacman` transactions** (via `pacman_watch`'s zero-idle `inotify` watcher)
//! 5. **Strict D-Bus progress notifications** (explicit `hints["value"]` only — no text scraping)
//!
//! Lifecycle rules:
//! - Micro-tasks finishing within `1000ms` (or already `>= 85%` done at `1000ms`) never appear.
//! - Completed visible tasks hold in emerald `"Done"` state for `4s` — and remain visible while the
//!   Live Activity island is open so the user can click **Open** or **Folder**.

use crate::pacman_watch::{self, PacmanStatus};
use crate::panels;
use crate::settings::settings;
use crate::steam_watch::{self, SteamDownload};
use crate::theme::{LIVE_ASK, LIVE_BLUE, LIVE_DONE, LIVE_FAIL, PAC_YELLOW};
use anti_webui::prelude::*;
use anti_webui::shell::{Job, JobServer, JobState, Notification, Urgency, job_server};
use crate::brand_icons::{self, Glyph};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

const DEBOUNCE: Duration = Duration::from_millis(1000);
const DONE_HOLD: Duration = Duration::from_millis(4000);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransferSource {
    Zen,
    Kio,
    Steam,
    Pacman,
    Dbus,
}

impl TransferSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Zen => "Zen Browser",
            Self::Kio => "Dolphin",
            Self::Steam => "Steam",
            Self::Pacman => "pacman",
            Self::Dbus => "Notification",
        }
    }

    pub fn accent(self) -> Color {
        match self {
            Self::Zen | Self::Kio | Self::Steam | Self::Dbus => rgb(LIVE_BLUE),
            Self::Pacman => rgb(PAC_YELLOW),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferStatus {
    Active,
    Paused,
    Completed,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct TransferItem {
    pub id: String,
    pub source: TransferSource,
    pub title: String,
    pub subtitle: String,
    pub compact_label: Option<String>,
    pub percent: Option<u8>,
    pub progress_ratio: Option<f32>,
    pub bytes_done: Option<u64>,
    pub bytes_total: Option<u64>,
    pub speed_bps: Option<u64>,
    /// How fast each part of the file came.
    pub trace: SpeedTrace,
    pub pacman: Option<PacmanTrack>,
    pub status: TransferStatus,
    pub can_pause: bool,
    pub can_cancel: bool,
    pub dest_path: Option<String>,
    pub dbus_actions: Vec<(String, String)>,
    pub native_id: u64,
    pub started_at: Instant,
    pub visible: bool,
    pub completed_at: Option<Instant>,
}

impl TransferItem {
    /// The color of its state.
    pub fn accent(&self) -> Color {
        match self.status {
            TransferStatus::Active => self.source.accent(),
            TransferStatus::Paused => rgb(LIVE_ASK),
            TransferStatus::Completed => rgb(LIVE_DONE),
            TransferStatus::Failed(_) => rgb(LIVE_FAIL),
        }
    }

    fn record_speed(&mut self) {
        if self.status == TransferStatus::Active
            && let (Some(ratio), Some(speed)) = (self.progress_ratio, self.speed_bps)
        {
            self.trace.record(ratio, speed as f32);
        }
    }

    /// "2.1 of 4.7 GB", or what the source says when it doesn't know the size.
    pub fn size_line(&self) -> String {
        match (self.bytes_done, self.bytes_total) {
            (_, Some(t)) if t > 0 && matches!(self.status, TransferStatus::Completed) => {
                format_bytes(t)
            }
            (Some(d), Some(t)) if t > 0 => format_part(d.min(t), t),
            (Some(d), None) if d > 0 => format_bytes(d),
            _ => self.subtitle.clone(),
        }
    }

    /// "2 min left", from how fast it has been lately.
    pub fn time_left(&self) -> Option<String> {
        if self.status != TransferStatus::Active {
            return None;
        }
        let left = self.bytes_total?.checked_sub(self.bytes_done?)?;
        let speed = self.trace.recent.max(self.speed_bps.unwrap_or(0) as f32 * 0.25);
        if speed < 1024.0 || left == 0 {
            return None;
        }
        Some(format_time_left((left as f64 / speed as f64) as u64))
    }
}

/// The parts of a file that the speed is kept for.
pub const TRACE_SLOTS: usize = 64;

/// How fast a file came, by its place in the file rather than by time: a part that is done never
/// changes again, so what is drawn of it stays as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeedTrace {
    /// Bytes a second. Negative where nothing is known.
    slots: [f32; TRACE_SLOTS],
    /// The slot that is being filled, with the sum and the number of its samples.
    current: Option<(usize, f32, u32)>,
    /// Never gets smaller, or the parts that are done would move.
    peak: f32,
    /// The speed lately, smoothed.
    recent: f32,
}

impl Default for SpeedTrace {
    fn default() -> Self {
        Self {
            slots: [-1.0; TRACE_SLOTS],
            current: None,
            peak: 0.0,
            recent: 0.0,
        }
    }
}

impl SpeedTrace {
    pub fn record(&mut self, ratio: f32, speed: f32) {
        if !ratio.is_finite() || !speed.is_finite() || speed < 0.0 {
            return;
        }
        self.recent = if self.recent > 0.0 {
            self.recent + (speed - self.recent) * 0.15
        } else {
            speed
        };
        let slot = ((ratio.clamp(0.0, 1.0) * TRACE_SLOTS as f32) as usize).min(TRACE_SLOTS - 1);
        match self.current {
            Some((at, sum, n)) if at == slot => self.current = Some((at, sum + speed, n + 1)),
            // The total grew, as when more files are added: what is done stays.
            Some((at, ..)) if slot < at => {}
            Some((at, sum, n)) => {
                let from = sum / n as f32;
                self.slots[at] = from;
                let steps = (slot - at) as f32;
                for i in at + 1..slot {
                    self.slots[i] = from + (speed - from) * ((i - at) as f32 / steps);
                }
                self.current = Some((slot, speed, 1));
            }
            None => self.current = Some((slot, speed, 1)),
        }
        // Not the single fastest sample: only what is drawn counts.
        self.peak = self.slots.iter().copied().fold(self.peak, f32::max).max(self.tip());
    }

    /// The speed where the download is.
    pub fn tip(&self) -> f32 {
        self.current.map_or(0.0, |(_, sum, n)| sum / n as f32)
    }

    pub fn peak(&self) -> f32 {
        self.peak
    }

    /// For the uniforms of `speed_graph.wgsl`.
    pub fn packed(&self) -> [[f32; 4]; TRACE_SLOTS / 4] {
        std::array::from_fn(|i| std::array::from_fn(|j| self.slots[i * 4 + j]))
    }
}

/// How far a transaction of `pacman` is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PacmanTrack {
    pub downloaded: u32,
    pub processed: u32,
    /// `None` until it is known.
    pub total: Option<u32>,
    /// All packages are in and the last hooks run.
    pub finishing: bool,
    pub done: bool,
}

pub fn compute_progress_ratio(
    percent: Option<u8>,
    bytes_done: Option<u64>,
    bytes_total: Option<u64>,
) -> Option<f32> {
    if let (Some(done), Some(total)) = (bytes_done, bytes_total)
        && total > 0
    {
        return Some((done.min(total) as f64 / total as f64).clamp(0.0, 1.0) as f32);
    }
    percent.map(|p| (p.min(100) as f32) / 100.0)
}

#[derive(Clone, PartialEq)]
pub struct TransfersPillSummary {
    pub glyph: Glyph,
    /// Shown as Pac-Man, when it is the only one.
    pub pacman: Option<PacmanTrack>,
    pub accent: Color,
    pub compact_text: String,
    pub label: String,
    pub session_key: String,
    pub peek_token: String,
    pub peek_text: Option<String>,
    pub all_completed: bool,
    pub active_count: usize,
    pub has_pausable: bool,
    pub has_paused: bool,
    pub has_completed: bool,
}

struct Store {
    items: Signal<Vec<TransferItem>>,
    debounce_owners: RefCell<HashMap<String, Owner>>,
    prune_owners: RefCell<HashMap<String, Owner>>,
    zen_rates: RefCell<HashMap<i64, (u64, Instant, Option<u64>)>>,
    job_srv: RefCell<Option<JobServer>>,
}

thread_local! {
    static STORE: Cell<Option<&'static Store>> = const { Cell::new(None) };
}

fn store() -> &'static Store {
    STORE.with(|cell| {
        if let Some(s) = cell.get() {
            return s;
        }
        let (s, _) = create_root(|| {
            Box::leak(Box::new(Store {
                items: signal(Vec::new()),
                debounce_owners: RefCell::new(HashMap::new()),
                prune_owners: RefCell::new(HashMap::new()),
                zen_rates: RefCell::new(HashMap::new()),
                job_srv: RefCell::new(None),
            })) as &'static Store
        });
        cell.set(Some(s));
        s
    })
}

/// Strictly checks whether a D-Bus notification carries an explicit numeric progress hint.
/// Plain-text `NN%` or `X/Y` values are intentionally NOT promoted.
pub fn owns_notification(n: &Notification) -> bool {
    if !settings().with(|s| s.live_activities.dbus_enabled()) {
        return false;
    }
    if n.urgency == Urgency::Critical {
        return false;
    }
    n.progress.is_some()
}

/// Initializes all 5 transfer producers and completion-retention effects.
pub fn install() {
    let st = store();

    // 1. Prune expired finished items as soon as the Live Activity dropdown closes.
    create_root(move || {
        let was_open = Cell::new(false);
        effect(move || {
            let open = panels::is_live_activity_any_open();
            if was_open.replace(open) && !open {
                prune_expired_completed(Instant::now());
            }
        });
    });

    // 2. React to per-source setting toggles (clearing disabled sources immediately).
    create_root(move || {
        effect(move || {
            let cfg = settings().with(|s| s.live_activities);
            let mut drop_ids = Vec::new();
            st.items.with_untracked(|list| {
                for it in list {
                    let allowed = match it.source {
                        TransferSource::Zen => cfg.zen_enabled(),
                        TransferSource::Kio => cfg.kio_enabled(),
                        TransferSource::Steam => cfg.steam_enabled(),
                        TransferSource::Pacman => cfg.pacman_enabled(),
                        TransferSource::Dbus => cfg.dbus_enabled(),
                    };
                    if !allowed {
                        drop_ids.push(it.id.clone());
                    }
                }
            });
            for id in drop_ids {
                remove_item(&id);
            }
        });
    });

    // 3. Dolphin / KDE KIO (`org.kde.kuiserver`).
    match job_server() {
        Ok(srv) => {
            *st.job_srv.borrow_mut() = Some(srv.clone());
            create_root(move || {
                let s_toggle = srv.clone();
                effect(move || {
                    let enabled = settings().with(|s| s.live_activities.kio_enabled());
                    s_toggle.set_enabled(enabled);
                });
                let s_jobs = srv;
                let last_seen = RefCell::new(HashMap::<u32, Job>::new());
                effect(move || {
                    if !settings().with(|s| s.live_activities.kio_enabled()) {
                        last_seen.borrow_mut().clear();
                        return;
                    }
                    let jobs = s_jobs.jobs();
                    let now = Instant::now();
                    let mut live_ids = HashSet::new();
                    for job in jobs {
                        live_ids.insert(job.id);
                        last_seen.borrow_mut().insert(job.id, job.clone());
                        sync_kio_job(job, now);
                    }
                    let gone: Vec<u32> = last_seen
                        .borrow()
                        .keys()
                        .copied()
                        .filter(|id| !live_ids.contains(id))
                        .collect();
                    for id in gone {
                        last_seen.borrow_mut().remove(&id);
                        let item_id = format!("kio:{id}");
                        // Only drop still-active entries; finished entries stay for DONE_HOLD.
                        let still_active = st.items.with_untracked(|l| {
                            l.iter().any(|it| {
                                it.id == item_id
                                    && matches!(
                                        it.status,
                                        TransferStatus::Active | TransferStatus::Paused
                                    )
                            })
                        });
                        if still_active {
                            remove_item(&item_id);
                        }
                    }
                });
            });
        }
        Err(e) => eprintln!("shoji-bar-4: KDE JobView server unavailable: {e}"),
    }

    // 4. Strict D-Bus progress notifications (`hints["value"]` only).
    if let Some(server) = crate::notify::server() {
        create_root(move || {
            let last_seen = RefCell::new(HashMap::<u32, (Notification, u8)>::new());
            effect(move || {
                if !settings().with(|s| s.live_activities.dbus_enabled()) {
                    last_seen.borrow_mut().clear();
                    return;
                }
                let list = server.notifications();
                let now = Instant::now();
                let mut current_ids = HashSet::new();
                for n in &list {
                    if !owns_notification(n) {
                        continue;
                    }
                    let pct = n.progress.unwrap_or(0).clamp(0, 100) as u8;
                    current_ids.insert(n.id);
                    last_seen.borrow_mut().insert(n.id, (n.clone(), pct));
                    let item_id = format!("dbus:{}", n.id);
                    let status = if pct >= 100 {
                        TransferStatus::Completed
                    } else {
                        TransferStatus::Active
                    };
                    let subtitle = {
                        let body = n.body_text();
                        if !body.is_empty() {
                            body
                        } else if !n.app_name.is_empty() {
                            n.app_name.clone()
                        } else {
                            String::new()
                        }
                    };
                    upsert_item(
                        TransferItem {
                            id: item_id,
                            source: TransferSource::Dbus,
                            title: if n.summary.is_empty() {
                                n.app_name.clone()
                            } else {
                                n.summary.clone()
                            },
                            subtitle,
                            compact_label: None,
                            percent: Some(pct),
                            progress_ratio: Some((pct as f32) / 100.0),
                            bytes_done: None,
                            bytes_total: None,
                            speed_bps: None,
                            trace: SpeedTrace::default(),
                            pacman: None,
                            status,
                            can_pause: false,
                            can_cancel: false,
                            dest_path: None,
                            dbus_actions: n.actions.clone(),
                            native_id: n.id as u64,
                            started_at: now,
                            visible: false,
                            completed_at: None,
                        },
                        now,
                    );
                }
                let disappeared: Vec<u32> = last_seen
                    .borrow()
                    .keys()
                    .copied()
                    .filter(|id| !current_ids.contains(id))
                    .collect();
                for id in disappeared {
                    if let Some((_, p)) = last_seen.borrow_mut().remove(&id) {
                        let item_id = format!("dbus:{id}");
                        if p >= 100 {
                            mark_completed(&item_id, None, now);
                        } else {
                            remove_item(&item_id);
                        }
                    }
                }
            });
        });
    }

    // 5. Steam downloads (`inotify`).
    let to_steam = ui_channel(move |snaps: Vec<SteamDownload>| {
        if !settings().with(|s| s.live_activities.steam_enabled()) {
            return;
        }
        let now = Instant::now();
        let mut seen = HashSet::new();
        for dl in snaps {
            let id = format!("steam:{}", dl.app_id);
            seen.insert(id.clone());
            if dl.completed {
                mark_completed(&id, Some("Complete".into()), now);
                continue;
            }
            let subtitle = format_steam_subtitle(&dl);
            let status = if dl.paused {
                TransferStatus::Paused
            } else {
                TransferStatus::Active
            };
            upsert_item(
                TransferItem {
                    id,
                    source: TransferSource::Steam,
                    title: dl.name,
                    subtitle,
                    compact_label: None,
                    percent: dl.percent,
                    progress_ratio: compute_progress_ratio(
                        dl.percent,
                        (dl.bytes_total > 0).then_some(dl.bytes_done),
                        (dl.bytes_total > 0).then_some(dl.bytes_total),
                    ),
                    bytes_done: (dl.bytes_total > 0).then_some(dl.bytes_done),
                    bytes_total: (dl.bytes_total > 0).then_some(dl.bytes_total),
                    speed_bps: dl.speed_bps,
                    trace: SpeedTrace::default(),
                    pacman: None,
                    status,
                    can_pause: false,
                    can_cancel: false,
                    dest_path: None,
                    dbus_actions: Vec::new(),
                    native_id: dl.app_id,
                    started_at: now,
                    visible: false,
                    completed_at: None,
                },
                now,
            );
        }
        let stale: Vec<String> = st.items.with_untracked(|list| {
            list.iter()
                .filter(|it| {
                    it.source == TransferSource::Steam
                        && matches!(it.status, TransferStatus::Active | TransferStatus::Paused)
                        && !seen.contains(&it.id)
                })
                .map(|it| it.id.clone())
                .collect()
        });
        for id in stale {
            remove_item(&id);
        }
    });
    steam_watch::install(move |snaps| to_steam.send(snaps));

    // 6. Official `pacman` transactions (`inotify`).
    let to_pacman = ui_channel(move |status: PacmanStatus| {
        if !settings().with(|s| s.live_activities.pacman_enabled()) {
            return;
        }
        let id = format!("pacman:{}", status.run_id);
        let now = Instant::now();
        let track = PacmanTrack {
            downloaded: status.downloaded_pkgs,
            processed: status.processed_pkgs,
            total: status.total_pkgs,
            finishing: status.finishing,
            done: status.completed,
        };
        if status.aborted {
            remove_item(&id);
            return;
        }
        if status.completed {
            upsert_item(
                TransferItem {
                    id: id.clone(),
                    source: TransferSource::Pacman,
                    title: status.title,
                    subtitle: status.phase,
                    compact_label: Some("Done".into()),
                    percent: Some(100),
                    progress_ratio: Some(1.0),
                    bytes_done: None,
                    bytes_total: None,
                    speed_bps: None,
                    trace: SpeedTrace::default(),
                    pacman: Some(track),
                    status: TransferStatus::Completed,
                    can_pause: false,
                    can_cancel: false,
                    dest_path: None,
                    dbus_actions: Vec::new(),
                    native_id: status.run_id,
                    started_at: now,
                    visible: false,
                    completed_at: None,
                },
                now,
            );
            return;
        }
        upsert_item(
            TransferItem {
                id,
                source: TransferSource::Pacman,
                title: status.title,
                subtitle: status.phase,
                compact_label: Some(status.compact_label),
                percent: None,
                progress_ratio: None,
                bytes_done: None,
                bytes_total: None,
                speed_bps: None,
                trace: SpeedTrace::default(),
                pacman: Some(track),
                status: TransferStatus::Active,
                can_pause: false,
                can_cancel: false,
                dest_path: None,
                dbus_actions: Vec::new(),
                native_id: status.run_id,
                started_at: now,
                visible: false,
                completed_at: None,
            },
            now,
        );
    });
    pacman_watch::install(move |st| to_pacman.send(st));

    // 7. Ask running Zen Browser bridge (if connected) to replay any active downloads.
    crate::browser_bridge::request_sync_downloads();
}

fn pretty_kio_app_name(app_name: &str, desktop_entry: &str) -> String {
    if !app_name.is_empty() && !app_name.contains('.') {
        return app_name.to_owned();
    }
    let candidate = if !app_name.is_empty() {
        app_name
    } else {
        desktop_entry
    };
    let last = candidate.rsplit('.').next().unwrap_or("").trim();
    if last.is_empty() {
        return "File transfer".into();
    }
    let mut chars = last.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => "File transfer".into(),
    }
}

fn classify_kio_state(state: JobState) -> Option<TransferStatus> {
    match state {
        JobState::Running => Some(TransferStatus::Active),
        JobState::Suspended => Some(TransferStatus::Paused),
        JobState::Finished { error_code: 0, .. } => Some(TransferStatus::Completed),
        // `KJob::KilledJobError` / `KIO::ERR_USER_CANCELED`: dismiss silently instead of Failed.
        JobState::Finished { error_code: 1, .. } => None,
        JobState::Finished { error_message, .. } => Some(TransferStatus::Failed(
            if error_message.is_empty() {
                "Transfer failed".into()
            } else {
                error_message
            },
        )),
    }
}

fn apply_kio_transfer(id: &str, native_id: u32, item: Option<TransferItem>, is_finished: bool, now: Instant) {
    let Some(item) = item else {
        remove_item(id);
        if let Some(srv) = store().job_srv.borrow().as_ref() {
            srv.dismiss(native_id);
        }
        return;
    };
    upsert_item(item, now);
    if is_finished
        && !store().items.with_untracked(|l| l.iter().any(|it| it.id == id))
        && let Some(srv) = store().job_srv.borrow().as_ref()
    {
        srv.dismiss(native_id);
    }
}

fn sync_kio_job(job: Job, now: Instant) {
    let id = format!("kio:{}", job.id);
    let is_finished = matches!(job.state, JobState::Finished { .. });
    let Some(status) = classify_kio_state(job.state.clone()) else {
        apply_kio_transfer(&id, job.id, None, true, now);
        return;
    };
    let title = if !job.title.is_empty() {
        job.title.clone()
    } else {
        pretty_kio_app_name(&job.app_name, &job.desktop_entry)
    };
    let dest_path = job.dest_url.as_deref().and_then(|u| {
        if let Ok(parsed) = url::Url::parse(u)
            && parsed.scheme() == "file"
        {
            return parsed.to_file_path().ok().map(|p| p.to_string_lossy().into_owned());
        }
        u.starts_with('/').then(|| u.to_owned())
    });
    let subtitle = format_kio_subtitle(&job);
    apply_kio_transfer(
        &id,
        job.id,
        Some(TransferItem {
            id: id.clone(),
            source: TransferSource::Kio,
            title,
            subtitle,
            compact_label: None,
            percent: job.percent,
            progress_ratio: compute_progress_ratio(job.percent, job.processed_bytes, job.total_bytes),
            bytes_done: job.processed_bytes,
            bytes_total: job.total_bytes,
            speed_bps: job.speed,
            trace: SpeedTrace::default(),
            pacman: None,
            status,
            can_pause: job.can_suspend,
            can_cancel: job.can_cancel,
            dest_path,
            dbus_actions: Vec::new(),
            native_id: job.id as u64,
            started_at: now,
            visible: false,
            completed_at: None,
        }),
        is_finished,
        now,
    );
}

fn basename(s: &str) -> &str {
    let trimmed = s.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

fn format_kio_subtitle(job: &Job) -> String {
    let mut parts = Vec::new();
    if let (Some(done), Some(total)) = (job.processed_bytes, job.total_bytes)
        && total > 0
    {
        parts.push(format!("{} / {}", format_bytes(done), format_bytes(total)));
    } else if let (Some(done), Some(total)) = (job.processed_files, job.total_files)
        && total > 0
    {
        parts.push(format!("{done} / {total} files"));
    } else if !job.info_message.is_empty() {
        parts.push(job.info_message.clone());
    }
    if !job.label1_value.is_empty() {
        let name = basename(&job.label1_value);
        if !name.is_empty() && parts.len() < 2 {
            parts.push(name.to_owned());
        }
    }
    parts.join(" · ")
}

fn format_steam_subtitle(dl: &SteamDownload) -> String {
    let mut parts = Vec::new();
    parts.push(dl.phase.clone());
    if dl.bytes_total > 0 && dl.bytes_done < dl.bytes_total {
        parts.push(format!(
            "{} / {}",
            format_bytes(dl.bytes_done),
            format_bytes(dl.bytes_total)
        ));
    } else if dl.staged_total > 0 && dl.staged_done < dl.staged_total {
        parts.push(format!(
            "{} / {}",
            format_bytes(dl.staged_done),
            format_bytes(dl.staged_total)
        ));
    }
    parts.join(" · ")
}

/// Parses a `browser-download <json>` payload forwarded by `browser_bridge.rs`.
pub fn ingest_zen_download(raw_json: &str) -> Result<(), String> {
    if !settings().with(|s| s.live_activities.zen_enabled()) {
        return Ok(());
    }
    let val: serde_json::Value =
        serde_json::from_str(raw_json).map_err(|e| format!("invalid browser download json: {e}"))?;
    let dl = val.get("download").unwrap_or(&val);
    let now = Instant::now();
    let st = store();

    let Some(id_num) = dl.get("id").and_then(serde_json::Value::as_i64) else {
        return Err("missing download id".into());
    };
    let error_str = dl
        .get("error")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let state_str = dl
        .get("state")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_else(|| {
            if !error_str.is_empty() {
                "interrupted"
            } else {
                "in_progress"
            }
        });
    let paused = dl
        .get("paused")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let can_resume = dl
        .get("canResume")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let is_paused = paused
        && can_resume
        && (state_str == "in_progress"
            || (state_str == "interrupted"
                && (error_str.is_empty() || error_str.eq_ignore_ascii_case("USER_CANCELED"))));
    let bytes_received = dl
        .get("bytesReceived")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let total_raw = dl
        .get("totalBytes")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(-1);
    let total_bytes = (total_raw > 0).then_some(total_raw as u64);

    let speed_bps = {
        let mut rates = st.zen_rates.borrow_mut();
        let spd = if is_paused {
            None
        } else if let Some((prev_b, prev_t, prev_s)) = rates.get(&id_num).copied() {
            let dt = now.saturating_duration_since(prev_t).as_secs_f64();
            if dt >= 0.3 && bytes_received >= prev_b {
                let inst = ((bytes_received - prev_b) as f64 / dt) as u64;
                Some(match prev_s {
                    Some(p) => ((p as f64 * 0.6) + (inst as f64 * 0.4)).round() as u64,
                    None => inst,
                })
            } else {
                prev_s
            }
        } else {
            None
        };
        if state_str == "complete" || (state_str == "interrupted" && !is_paused) {
            rates.remove(&id_num);
        } else {
            rates.insert(id_num, (bytes_received, now, spd));
        }
        spd
    };

    let item = build_zen_transfer(dl, id_num, bytes_received, total_bytes, speed_bps, now);
    if state_str == "interrupted"
        && !is_paused
        && (error_str.is_empty() || error_str.eq_ignore_ascii_case("USER_CANCELED"))
    {
        remove_item(&item.id);
    } else {
        upsert_item(item, now);
    }
    Ok(())
}

fn build_zen_transfer(
    dl: &serde_json::Value,
    id_num: i64,
    bytes_received: u64,
    total_bytes: Option<u64>,
    speed_bps: Option<u64>,
    now: Instant,
) -> TransferItem {
    let filename = dl
        .get("filename")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let url_str = dl
        .get("finalUrl")
        .or_else(|| dl.get("url"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let title = if !filename.is_empty() {
        basename(filename).to_owned()
    } else if !url_str.is_empty() {
        url::Url::parse(url_str)
            .ok()
            .and_then(|u| {
                u.path_segments()
                    .and_then(|mut s| s.next_back())
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        percent_decode_simple(s)
                    })
            })
            .unwrap_or_else(|| "Download".into())
    } else {
        "Download".into()
    };
    let error_str = dl
        .get("error")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let state_str = dl
        .get("state")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_else(|| {
            if !error_str.is_empty() {
                "interrupted"
            } else {
                "in_progress"
            }
        });
    let paused = dl
        .get("paused")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let can_resume = dl
        .get("canResume")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let is_paused = paused
        && can_resume
        && (state_str == "in_progress"
            || (state_str == "interrupted"
                && (error_str.is_empty() || error_str.eq_ignore_ascii_case("USER_CANCELED"))));
    let status = if state_str == "complete" {
        TransferStatus::Completed
    } else if is_paused {
        TransferStatus::Paused
    } else if state_str == "interrupted" {
        TransferStatus::Failed(if error_str.is_empty() {
            "Interrupted".to_owned()
        } else {
            error_str.to_owned()
        })
    } else {
        TransferStatus::Active
    };
    let percent = match status {
        TransferStatus::Completed => Some(100),
        _ => total_bytes.map(|t| {
            ((bytes_received.min(t) as f64 / t as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8
        }),
    };
    let mut parts = Vec::new();
    match (status == TransferStatus::Completed, total_bytes) {
        (true, Some(t)) => parts.push(format_bytes(t)),
        (true, None) if bytes_received > 0 => parts.push(format_bytes(bytes_received)),
        (false, Some(t)) => parts.push(format!("{} / {}", format_bytes(bytes_received), format_bytes(t))),
        (false, None) if bytes_received > 0 => parts.push(format_bytes(bytes_received)),
        _ => {}
    }
    let dest_path = (!filename.is_empty()).then(|| filename.to_owned());

    let progress_ratio = match status {
        TransferStatus::Completed => Some(1.0),
        _ => compute_progress_ratio(percent, Some(bytes_received), total_bytes),
    };
    TransferItem {
        id: format!("zen:{id_num}"),
        source: TransferSource::Zen,
        title,
        subtitle: parts.join(" · "),
        compact_label: None,
        percent,
        progress_ratio,
        bytes_done: Some(bytes_received),
        bytes_total: total_bytes,
        speed_bps,
        trace: SpeedTrace::default(),
        pacman: None,
        status,
        can_pause: can_resume || !paused,
        can_cancel: true,
        dest_path,
        dbus_actions: Vec::new(),
        native_id: id_num.max(0) as u64,
        started_at: now,
        visible: false,
        completed_at: None,
    }
}

fn percent_decode_simple(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Drops active Zen downloads (e.g. when Zen closes). Completed items follow `DONE_HOLD`.
pub fn clear_zen_downloads() {
    let st = store();
    st.zen_rates.borrow_mut().clear();
    let active_ids: Vec<String> = st.items.with_untracked(|list| {
        list.iter()
            .filter(|it| {
                it.source == TransferSource::Zen
                    && matches!(it.status, TransferStatus::Active | TransferStatus::Paused)
            })
            .map(|it| it.id.clone())
            .collect()
    });
    for id in active_ids {
        remove_item(&id);
    }
}

fn upsert_item(mut incoming: TransferItem, now: Instant) {
    let st = store();
    let id = incoming.id.clone();
    let is_terminal = matches!(
        incoming.status,
        TransferStatus::Completed | TransferStatus::Failed(_)
    );
    let mut arm_debounce = false;
    let mut arm_prune = false;
    let mut drop_now = false;

    st.items.update(|list| {
        if let Some(existing) = list.iter_mut().find(|it| it.id == id) {
            if is_terminal && !existing.visible {
                // Finished before debounce threshold: drop silently without flickering the bar.
                drop_now = true;
                list.retain(|it| it.id != id);
                return;
            }
            let was_terminal = matches!(
                existing.status,
                TransferStatus::Completed | TransferStatus::Failed(_)
            );
            incoming.started_at = existing.started_at;
            incoming.visible = existing.visible;
            if incoming.progress_ratio.is_none() {
                incoming.progress_ratio =
                    compute_progress_ratio(incoming.percent, incoming.bytes_done, incoming.bytes_total);
            }
            if incoming.dest_path.is_none() {
                incoming.dest_path = existing.dest_path.clone();
            }
            incoming.trace = std::mem::take(&mut existing.trace);
            incoming.record_speed();
            if is_terminal {
                incoming.completed_at = existing.completed_at.or(Some(now));
                if !was_terminal {
                    arm_prune = true;
                }
            } else {
                incoming.completed_at = None;
            }
            *existing = incoming;
        } else if is_terminal {
            // Arrived already finished without ever running >= debounce: ignore.
        } else {
            incoming.visible = false;
            incoming.started_at = now;
            incoming.completed_at = None;
            if incoming.progress_ratio.is_none() {
                incoming.progress_ratio =
                    compute_progress_ratio(incoming.percent, incoming.bytes_done, incoming.bytes_total);
            }
            incoming.record_speed();
            list.push(incoming);
            arm_debounce = true;
        }
    });

    if drop_now {
        cancel_timers(&id);
        return;
    }
    if arm_debounce {
        schedule_debounce(&id);
    }
    if arm_prune {
        cancel_debounce(&id);
        schedule_prune(&id);
    }
}

fn mark_completed(id: &str, subtitle_override: Option<String>, now: Instant) {
    let st = store();
    let mut drop_now = false;
    let mut arm_prune = false;
    st.items.update(|list| {
        if let Some(it) = list.iter_mut().find(|x| x.id == id) {
            if !it.visible {
                drop_now = true;
                list.retain(|x| x.id != id);
                return;
            }
            if !matches!(it.status, TransferStatus::Completed) {
                it.status = TransferStatus::Completed;
                it.percent = Some(100);
                it.progress_ratio = Some(1.0);
                it.speed_bps = None;
                it.completed_at = Some(now);
                if let Some(sub) = subtitle_override {
                    it.subtitle = sub;
                }
                arm_prune = true;
            }
        }
    });
    if drop_now {
        cancel_timers(id);
    } else if arm_prune {
        cancel_debounce(id);
        schedule_prune(id);
    }
}

fn remove_item(id: &str) {
    cancel_timers(id);
    let st = store();
    st.items.update(|list| list.retain(|it| it.id != id));
}

fn cancel_debounce(id: &str) {
    if let Some(o) = store().debounce_owners.borrow_mut().remove(id) {
        o.dispose();
    }
}

fn cancel_timers(id: &str) {
    let st = store();
    if let Some(o) = st.debounce_owners.borrow_mut().remove(id) {
        o.dispose();
    }
    if let Some(o) = st.prune_owners.borrow_mut().remove(id) {
        o.dispose();
    }
}

fn should_promote_after_debounce(it: &TransferItem) -> bool {
    match it.status {
        TransferStatus::Paused => true,
        TransferStatus::Active => it.progress_ratio.is_none_or(|r| r < 0.85),
        TransferStatus::Completed | TransferStatus::Failed(_) => false,
    }
}

fn schedule_debounce(id: &str) {
    let st = store();
    let id_owned = id.to_owned();
    let id_key = id_owned.clone();
    let (_, owner) = create_root(move || {
        set_timeout(DEBOUNCE, move || {
            let st = store();
            st.debounce_owners.borrow_mut().remove(&id_owned);
            if st.items.is_alive() {
                st.items.update(|list| {
                    if let Some(it) = list.iter_mut().find(|x| x.id == id_owned)
                        && should_promote_after_debounce(it)
                    {
                        it.visible = true;
                    }
                });
            }
        });
    });
    if let Some(old) = st.debounce_owners.borrow_mut().insert(id_key, owner) {
        old.dispose();
    }
}

fn schedule_prune(id: &str) {
    let st = store();
    let id_owned = id.to_owned();
    let id_key = id_owned.clone();
    let (_, owner) = create_root(move || {
        set_timeout(DONE_HOLD + Duration::from_millis(50), move || {
            store().prune_owners.borrow_mut().remove(&id_owned);
            prune_expired_completed(Instant::now());
        });
    });
    if let Some(old) = st.prune_owners.borrow_mut().insert(id_key, owner) {
        old.dispose();
    }
}

fn prune_expired_completed(now: Instant) {
    if panels::is_live_activity_any_open() {
        return;
    }
    let st = store();
    let expired: Vec<String> = st.items.with_untracked(|list| {
        list.iter()
            .filter(|it| {
                matches!(
                    it.status,
                    TransferStatus::Completed | TransferStatus::Failed(_)
                ) && it
                    .completed_at
                    .is_some_and(|t| now.saturating_duration_since(t) >= DONE_HOLD)
            })
            .map(|it| it.id.clone())
            .collect()
    });
    for id in expired {
        if let Some(nid) = id.strip_prefix("kio:").and_then(|s| s.parse::<u32>().ok())
            && let Some(srv) = st.job_srv.borrow().as_ref()
        {
            srv.dismiss(nid);
        }
        remove_item(&id);
    }
}

/// Returns all currently visible transfers sorted by status (`Active`, `Paused`, `Completed/Failed`).
pub fn visible_items() -> Vec<TransferItem> {
    let mut out: Vec<TransferItem> = store()
        .items
        .with(|list| list.iter().filter(|it| it.visible).cloned().collect());
    out.sort_by_key(|it| {
        let rank = match it.status {
            TransferStatus::Active => 0u8,
            TransferStatus::Paused => 1,
            TransferStatus::Completed => 2,
            TransferStatus::Failed(_) => 3,
        };
        (rank, it.started_at)
    });
    out
}

fn aggregate_percent(active: &[&TransferItem]) -> Option<u8> {
    let mut sum_done = 0u128;
    let mut sum_total = 0u128;
    for it in active {
        if let (Some(d), Some(t)) = (it.bytes_done, it.bytes_total)
            && t > 0
        {
            sum_done += d.min(t) as u128;
            sum_total += t as u128;
        }
    }
    if sum_total > 0 {
        return Some(((sum_done as f64 / sum_total as f64) * 100.0).round() as u8);
    }
    let pcts: Vec<u32> = active.iter().filter_map(|it| it.percent.map(u32::from)).collect();
    if !pcts.is_empty() {
        return Some((pcts.iter().sum::<u32>() as f64 / pcts.len() as f64).round() as u8);
    }
    None
}

/// Builds the combined top-bar pill summary across all visible transfers.
pub fn pill_summary() -> Option<TransfersPillSummary> {
    let visible = visible_items();
    if visible.is_empty() {
        return None;
    }
    let active: Vec<&TransferItem> = visible
        .iter()
        .filter(|it| matches!(it.status, TransferStatus::Active | TransferStatus::Paused))
        .collect();
    let has_pausable = active.iter().any(|it| it.can_pause);
    let has_paused = active
        .iter()
        .any(|it| matches!(it.status, TransferStatus::Paused));
    let has_completed = visible.iter().any(|it| {
        matches!(
            it.status,
            TransferStatus::Completed | TransferStatus::Failed(_)
        )
    });
    let mut key_parts: Vec<&str> = visible.iter().map(|it| it.id.as_str()).collect();
    key_parts.sort_unstable();
    let session_key = key_parts.join(",");

    if active.is_empty() {
        let all_failed = visible
            .iter()
            .all(|it| matches!(it.status, TransferStatus::Failed(_)));
        let (glyph, accent, compact_text) = if all_failed {
            (brand_icons::CLOSE, rgb(LIVE_FAIL), "Error".to_owned())
        } else {
            (brand_icons::CHECK, rgb(LIVE_DONE), "Done".to_owned())
        };
        let first = visible.first()?;
        return Some(TransfersPillSummary {
            glyph,
            pacman: None,
            accent,
            compact_text: compact_text.clone(),
            label: "Transfers".into(),
            session_key: session_key.clone(),
            peek_token: format!("done:{session_key}"),
            peek_text: Some(format!("{} · {compact_text}", first.title)),
            all_completed: true,
            active_count: 0,
            has_pausable: false,
            has_paused: false,
            has_completed: true,
        });
    }

    if active.len() == 1 {
        let it = active[0];
        let compact_text = if matches!(it.status, TransferStatus::Paused) {
            "Paused".to_owned()
        } else if let Some(p) = it.percent {
            format!("{p}%")
        } else if let Some(ref lbl) = it.compact_label {
            lbl.clone()
        } else {
            "…".to_owned()
        };
        let peek_text = match it.speed_bps.filter(|&s| s > 0 && matches!(it.status, TransferStatus::Active)) {
            Some(spd) => format!("{} · {}", it.title, format_speed(spd)),
            None => it.title.clone(),
        };
        return Some(TransfersPillSummary {
            glyph: brand_icons::ARROW_DOWN,
            pacman: it.pacman,
            accent: it.accent(),
            compact_text,
            label: "Transfers".into(),
            session_key: session_key.clone(),
            peek_token: format!("one:{}:{}", it.id, it.title),
            peek_text: Some(peek_text),
            all_completed: false,
            active_count: 1,
            has_pausable,
            has_paused,
            has_completed,
        });
    }

    let n = active.len();
    let compact_text = match aggregate_percent(&active) {
        Some(pct) => format!("{n} · {pct}%"),
        None => format!("{n} active"),
    };
    let total_speed: u64 = active
        .iter()
        .filter(|it| matches!(it.status, TransferStatus::Active))
        .filter_map(|it| it.speed_bps)
        .sum();
    let peek_text = if total_speed > 0 {
        format!("{n} transfers · {}", format_speed(total_speed))
    } else {
        format!("{n} transfers")
    };
    Some(TransfersPillSummary {
        glyph: brand_icons::ARROW_DOWN,
        pacman: None,
        accent: rgb(LIVE_BLUE),
        compact_text,
        label: "Transfers".into(),
        session_key: session_key.clone(),
        peek_token: format!("multi:{session_key}"),
        peek_text: Some(peek_text),
        all_completed: false,
        active_count: n,
        has_pausable,
        has_paused,
        has_completed,
    })
}

pub fn toggle_pause(id: &str) {
    let target = store()
        .items
        .with_untracked(|l| l.iter().find(|it| it.id == id).cloned());
    let Some(it) = target else {
        return;
    };
    let pause = matches!(it.status, TransferStatus::Active);
    match it.source {
        TransferSource::Zen => {
            crate::browser_bridge::control_download(
                if pause { "suspend" } else { "resume" },
                it.native_id as i64,
            );
        }
        TransferSource::Kio => {
            if let Some(srv) = store().job_srv.borrow().as_ref()
                && let Some(job) = srv
                    .jobs()
                    .into_iter()
                    .find(|j| j.id == it.native_id as u32)
            {
                if pause {
                    job.suspend();
                } else {
                    job.resume();
                }
            }
        }
        _ => {}
    }
}

pub fn pause_all() {
    let ids: Vec<String> = visible_items()
        .into_iter()
        .filter(|it| it.can_pause && matches!(it.status, TransferStatus::Active))
        .map(|it| it.id)
        .collect();
    for id in ids {
        toggle_pause(&id);
    }
}

pub fn resume_all() {
    let ids: Vec<String> = visible_items()
        .into_iter()
        .filter(|it| it.can_pause && matches!(it.status, TransferStatus::Paused))
        .map(|it| it.id)
        .collect();
    for id in ids {
        toggle_pause(&id);
    }
}

pub fn cancel(id: &str) {
    let target = store()
        .items
        .with_untracked(|l| l.iter().find(|it| it.id == id).cloned());
    let Some(it) = target else {
        return;
    };
    match it.source {
        TransferSource::Zen => {
            crate::browser_bridge::control_download("cancel", it.native_id as i64);
        }
        TransferSource::Kio => {
            if let Some(srv) = store().job_srv.borrow().as_ref()
                && let Some(job) = srv
                    .jobs()
                    .into_iter()
                    .find(|j| j.id == it.native_id as u32)
            {
                job.cancel();
            }
        }
        _ => {}
    }
}

pub fn dismiss(id: &str) {
    if let Some(nid) = id.strip_prefix("dbus:").and_then(|s| s.parse::<u32>().ok()) {
        crate::notify::dismiss(nid);
    } else if let Some(nid) = id.strip_prefix("kio:").and_then(|s| s.parse::<u32>().ok())
        && let Some(srv) = store().job_srv.borrow().as_ref()
    {
        srv.dismiss(nid);
    }
    remove_item(id);
}

pub fn clear_finished() {
    let ids: Vec<String> = store().items.with_untracked(|list| {
        list.iter()
            .filter(|it| {
                matches!(
                    it.status,
                    TransferStatus::Completed | TransferStatus::Failed(_)
                )
            })
            .map(|it| it.id.clone())
            .collect()
    });
    for id in ids {
        dismiss(&id);
    }
}

pub fn invoke_dbus_action(native_id: u64, key: &str) {
    if let Some(srv) = crate::notify::server()
        && let Some(n) = srv
            .notifications()
            .into_iter()
            .find(|n| n.id == native_id as u32)
    {
        n.invoke(key);
    }
}

pub fn open_file(path: &str) {
    let _ = Command::new("xdg-open").arg(path).spawn();
}

pub fn show_in_folder(path: &str) {
    let ok = Command::new("dolphin")
        .args(["--select", path])
        .spawn()
        .is_ok();
    if !ok
        && let Some(parent) = Path::new(path).parent()
    {
        let _ = Command::new("xdg-open").arg(parent).spawn();
    }
}

pub fn open_steam_downloads() {
    let _ = Command::new("xdg-open")
        .arg("steam://open/downloads")
        .spawn();
    crate::browser_bridge::activate_window_by_app("steam");
}

pub fn focus_terminal() {
    let terminals = [
        "ghostty",
        "kitty",
        "alacritty",
        "foot",
        "wezterm",
        "konsole",
        "org.kde.konsole",
    ];
    let all = anti_webui::shell::toplevels().all();
    let best = all
        .iter()
        .filter(|t| {
            let id = t.app_id.to_ascii_lowercase();
            terminals.iter().any(|term| id.contains(term))
        })
        .max_by_key(|t| {
            let title = t.title.to_ascii_lowercase();
            u8::from(
                title.contains("pacman")
                    || title.contains("paru")
                    || title.contains("yay")
                    || title.contains("sudo"),
            )
        });
    if let Some(win) = best {
        if win.minimized {
            drop(win.set_minimized(false));
        }
        drop(win.activate());
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// "2.1 of 4.7 GB", with the unit once when both have the same.
pub fn format_part(done: u64, total: u64) -> String {
    let (d, t) = (format_bytes(done), format_bytes(total));
    match (d.rsplit_once(' '), t.rsplit_once(' ')) {
        (Some((n, du)), Some((_, tu))) if du == tu => format!("{n} of {t}"),
        _ => format!("{d} of {t}"),
    }
}

pub fn format_time_left(secs: u64) -> String {
    match secs {
        0..60 => format!("{} s left", secs.max(1).div_ceil(5) * 5),
        60..3600 => format!("{} min left", secs.div_ceil(60)),
        _ => format!("{} h {} min left", secs / 3600, secs % 3600 / 60),
    }
}

pub fn format_speed(bps: u64) -> String {
    format!("{}/s", format_bytes(bps))
}

/// A trace up to `ratio` with these speeds, in MB/s, spread over it.
fn demo_trace(speeds: &[u32], ratio: f32) -> SpeedTrace {
    let mut t = SpeedTrace::default();
    let last = (speeds.len() - 1) as f32;
    for i in 0..=100 {
        let at = i as f32 / 100.0;
        let p = at * last;
        let (a, b) = (speeds[p as usize] as f32, speeds[(p as usize + 1).min(speeds.len() - 1)] as f32);
        t.record(at * ratio, (a + (b - a) * p.fract()) * 1_000_000.0);
    }
    t
}

/// Seeds deterministic Transfers demo rows for headless `preview --demo-activities`.
pub(crate) fn install_preview_demo() {
    let now = Instant::now();
    store().items.set(vec![
        TransferItem {
            id: "zen:9001".into(),
            source: TransferSource::Zen,
            title: "cachyos-desktop-linux.iso".into(),
            subtitle: "1.4 GB / 2.1 GB".into(),
            compact_label: None,
            percent: Some(68),
            progress_ratio: Some(0.667),
            bytes_done: Some(1_400_000_000),
            bytes_total: Some(2_100_000_000),
            speed_bps: Some(84_000_000),
            trace: demo_trace(&[24, 38, 52, 61, 58, 72, 80, 76, 84, 92, 88, 79, 86, 90, 82, 84,], 0.667),
            pacman: None,
            status: TransferStatus::Active,
            can_pause: true,
            can_cancel: true,
            dest_path: Some("/home/theowl77/Downloads/cachyos-desktop-linux.iso".into()),
            dbus_actions: Vec::new(),
            native_id: 9001,
            started_at: now,
            visible: true,
            completed_at: None,
        },
        TransferItem {
            id: "kio:9002".into(),
            source: TransferSource::Kio,
            title: "Copying 14 files".into(),
            subtitle: "610 MB / 1.4 GB".into(),
            compact_label: None,
            percent: Some(42),
            progress_ratio: Some(0.436),
            bytes_done: Some(610_000_000),
            bytes_total: Some(1_400_000_000),
            speed_bps: Some(320_000_000),
            trace: demo_trace(&[140, 210, 280, 265, 310, 340, 290, 305, 330, 350, 315, 300, 325, 335, 318, 320,], 0.436),
            pacman: None,
            status: TransferStatus::Active,
            can_pause: true,
            can_cancel: true,
            dest_path: Some("/home/theowl77/Documents".into()),
            dbus_actions: Vec::new(),
            native_id: 9002,
            started_at: now,
            visible: true,
            completed_at: None,
        },
        TransferItem {
            id: "pacman:9003".into(),
            source: TransferSource::Pacman,
            title: "System upgrade".into(),
            subtitle: "Upgrading mesa".into(),
            compact_label: Some("12/40".into()),
            percent: None,
            progress_ratio: None,
            bytes_done: None,
            bytes_total: None,
            speed_bps: None,
            trace: SpeedTrace::default(),
            pacman: Some(PacmanTrack {
                downloaded: 33,
                processed: 12,
                total: Some(40),
                finishing: false,
                done: false,
            }),
            status: TransferStatus::Active,
            can_pause: false,
            can_cancel: false,
            dest_path: None,
            dbus_actions: Vec::new(),
            native_id: 9003,
            started_at: now,
            visible: true,
            completed_at: None,
        },
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_item(id: &str, pct: Option<u8>, done: Option<u64>, total: Option<u64>) -> TransferItem {
        TransferItem {
            id: id.into(),
            source: TransferSource::Zen,
            title: id.into(),
            subtitle: String::new(),
            compact_label: None,
            percent: pct,
            progress_ratio: compute_progress_ratio(pct, done, total),
            bytes_done: done,
            bytes_total: total,
            speed_bps: None,
            trace: SpeedTrace::default(),
            pacman: None,
            status: TransferStatus::Active,
            can_pause: true,
            can_cancel: true,
            dest_path: None,
            dbus_actions: Vec::new(),
            native_id: 1,
            started_at: Instant::now(),
            visible: true,
            completed_at: None,
        }
    }

    #[test]
    fn suppresses_nearly_finished_items_after_debounce() {
        assert_eq!(DEBOUNCE, Duration::from_millis(1000));
        let almost_done = mk_item("small", Some(90), Some(900), Some(1000));
        assert!(!should_promote_after_debounce(&almost_done));
        let mid = mk_item("big", Some(40), Some(400), Some(1000));
        assert!(should_promote_after_debounce(&mid));
        let mut paused = mk_item("paused", Some(95), Some(950), Some(1000));
        paused.status = TransferStatus::Paused;
        assert!(should_promote_after_debounce(&paused));
    }

    #[test]
    fn parts_of_a_file_that_are_done_never_change() {
        let mut t = SpeedTrace::default();
        let mut before = t.clone();
        let mut seed = 7u32;
        for i in 0..2000 {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            // Uneven steps that skip slots now and then, and one step back.
            let ratio = (i as f32 / 2000.0 + if i % 97 == 0 { 0.03 } else { 0.0 }).min(1.0);
            t.record(ratio, (seed >> 16) as f32 * 1000.0);
            assert!(t.peak >= before.peak, "the scale shrank at {ratio}");
            for (a, b) in before.slots.iter().zip(&t.slots) {
                assert!(*a < 0.0 || a == b, "a finished part changed at {ratio}");
            }
            before = t.clone();
        }
        let (at, ..) = t.current.unwrap();
        // What came before the first sample stays unknown; from there on nothing is left out.
        let first = t.slots.iter().position(|v| *v >= 0.0).unwrap();
        assert!(first <= 2 && t.slots[first..at].iter().all(|v| *v >= 0.0));
        assert!(t.slots.iter().all(|v| *v <= t.peak()));
    }

    #[test]
    fn says_size_and_time_left_shortly() {
        let gb = 1024 * 1024 * 1024;
        assert_eq!(format_part(gb * 2, gb * 4), "2.0 of 4.0 GB");
        assert_eq!(format_part(1024 * 512, gb), "512 KB of 1.0 GB");
        assert_eq!(format_time_left(8), "10 s left");
        assert_eq!(format_time_left(61), "2 min left");
        assert_eq!(format_time_left(3700), "1 h 1 min left");
    }

    #[test]
    fn formats_bytes_and_speeds_cleanly() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(12 * 1024 * 1024), "12 MB");
        assert_eq!(format_bytes(1_610_612_736), "1.5 GB");
        assert_eq!(format_speed(50 * 1024 * 1024), "50 MB/s");
    }

    #[test]
    fn computes_weighted_aggregate_percent() {
        let a = mk_item("a", Some(100), Some(100), Some(100));
        let b = mk_item("b", Some(0), Some(0), Some(900));
        assert_eq!(aggregate_percent(&[&a, &b]), Some(10));

        let c = mk_item("c", Some(40), None, None);
        let d = mk_item("d", Some(80), None, None);
        assert_eq!(aggregate_percent(&[&c, &d]), Some(60));
    }

    #[test]
    fn builds_zen_transfer_with_firefox_unknown_size_and_url_fallback() {
        let dl = serde_json::json!({
            "id": 7,
            "filename": "",
            "url": "https://example.org/files/my%20archive.tar.zst",
            "bytesReceived": 4096,
            "totalBytes": -1,
            "state": "in_progress",
            "paused": false,
            "canResume": true
        });
        let it = build_zen_transfer(&dl, 7, 4096, None, Some(2048), Instant::now());
        assert_eq!(it.id, "zen:7");
        assert_eq!(it.title, "my archive.tar.zst");
        assert_eq!(it.percent, None);
        assert_eq!(it.subtitle, "4 KB");
        assert_eq!(it.size_line(), "4 KB");
    }

    #[test]
    fn micro_task_finishing_before_debounce_is_dropped_silently() {
        let ((), owner) = create_root(|| {
            let now = Instant::now();
            store().items.set(Vec::new());
            let mut it = mk_item("kio:99", Some(10), Some(10), Some(100));
            it.visible = false;
            upsert_item(it, now);
            assert!(visible_items().is_empty());

            // Complete before 400ms debounce fires -> must disappear without showing Done.
            mark_completed("kio:99", None, now + Duration::from_millis(50));
            assert!(store().items.with_untracked(|l| l.is_empty()));
            assert!(visible_items().is_empty());
        });
        owner.dispose();
    }

    #[test]
    fn zen_pause_cancel_and_error_states_classify_correctly() {
        let now = Instant::now();
        let pause_dl = serde_json::json!({
            "id": 15,
            "filename": "/tmp/file.iso",
            "bytesReceived": 200,
            "totalBytes": 1000,
            "state": "interrupted",
            "paused": true,
            "canResume": true,
            "error": "USER_CANCELED"
        });
        let paused_item = build_zen_transfer(&pause_dl, 15, 200, Some(1000), None, now);
        assert_eq!(paused_item.status, TransferStatus::Paused);

        let err_dl = serde_json::json!({
            "id": 16,
            "filename": "/tmp/file.iso",
            "bytesReceived": 200,
            "totalBytes": 1000,
            "state": "interrupted",
            "paused": false,
            "canResume": false,
            "error": "NETWORK_FAILED"
        });
        let err_item = build_zen_transfer(&err_dl, 16, 200, Some(1000), None, now);
        assert_eq!(err_item.status, TransferStatus::Failed("NETWORK_FAILED".into()));

        // Cancelling removes the item from store immediately.
        let ((), owner) = create_root(|| {
            store().items.set(Vec::new());
            let mut active = mk_item("zen:17", Some(30), Some(300), Some(1000));
            active.visible = true;
            store().items.set(vec![active]);
            assert_eq!(visible_items().len(), 1);

            let cancel_json = serde_json::json!({
                "event": "update",
                "download": {
                    "id": 17,
                    "state": "interrupted",
                    "paused": false,
                    "canResume": false,
                    "error": "USER_CANCELED"
                }
            })
            .to_string();
            ingest_zen_download(&cancel_json).unwrap();
            assert!(store().items.with_untracked(|l| l.is_empty()));
        });
        owner.dispose();
    }

    #[test]
    fn kio_cancel_removes_active_item_and_real_error_marks_failed() {
        assert_eq!(pretty_kio_app_name("org.kde.dolphin", "org.kde.dolphin"), "Dolphin");
        assert_eq!(pretty_kio_app_name("Dolphin", "org.kde.dolphin"), "Dolphin");
        assert_eq!(pretty_kio_app_name("", "org.kde.ark"), "Ark");
        assert_eq!(pretty_kio_app_name("", ""), "File transfer");

        let ((), owner) = create_root(|| {
            let now = Instant::now();
            store().items.set(Vec::new());

            let mut active = mk_item("kio:42", Some(35), Some(350), Some(1000));
            active.source = TransferSource::Kio;
            active.visible = true;
            store().items.set(vec![active.clone()]);

            // error_code = 1 (KJob::KilledJobError / KIO::ERR_USER_CANCELED) drops silently.
            let cancelled = classify_kio_state(JobState::Finished {
                error_code: 1,
                error_message: String::new(),
            });
            assert_eq!(cancelled, None);
            apply_kio_transfer("kio:42", 42, None, true, now);
            assert!(store().items.with_untracked(|l| l.is_empty()));

            // error_code = 111 (real error) keeps Failed status.
            store().items.set(vec![active.clone()]);
            let failed_status = classify_kio_state(JobState::Finished {
                error_code: 111,
                error_message: "Disk full".into(),
            })
            .unwrap();
            assert_eq!(failed_status, TransferStatus::Failed("Disk full".into()));
            let mut failed_item = active;
            failed_item.status = failed_status;
            apply_kio_transfer("kio:42", 42, Some(failed_item), true, now);
            let stored = store().items.with_untracked(|l| l.clone());
            assert_eq!(stored.len(), 1);
            assert_eq!(stored[0].status, TransferStatus::Failed("Disk full".into()));
        });
        owner.dispose();
    }
}
