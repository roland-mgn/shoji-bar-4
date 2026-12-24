//! Per-AI / LLM Live Activities store and zero-idle collectors.
//!
//! Tracks each assistant independently so every active AI gets its own pill on the top
//! bar (`Antigravity`, `Claude Code`, `Claude Desktop`, `Codex`, Zen Web AIs: `ChatGPT`, `Gemini`,
//! `Claude.ai`, plus generic `shoji-bar-4 msg ai` IPC agents). Multiple concurrent tasks for the
//! same AI collapse under that AI's single pill and differentiate inside its island, one
//! row for each.
//!
//! Collectors (all zero-idle):
//! 1. **Antigravity**: `inotify` tail on `~/.gemini/antigravity/brain/*/.system_generated/logs/transcript.jsonl`
//! 2. **Claude Code**: `shoji-bar-4 ai-hook claude-code` + `inotify` on `~/.claude/todos`
//! 3. **Claude Desktop**: D-Bus notifications (`notify::watch_server`) + optional `~/.config/Claude/logs`
//! 4. **Codex**: `shoji-bar-4 ai-hook codex` + `inotify` on `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl`
//! 5. **Zen Web AIs**: background `list_ai_tabs` poll every `3s` strictly while a Zen window is open

use crate::panels;
use crate::pill_stack::{self, Entry, News, Stack};
use crate::settings::settings;
use anti_webui::prelude::*;
use anti_webui::shell::{Notification, toplevels};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const DONE_HOLD: Duration = Duration::from_secs(6);
const STALE_AFTER: Duration = Duration::from_secs(90);
const WATCHDOG_INTERVAL: Duration = Duration::from_secs(15);
const WEB_POLL_INTERVAL: Duration = Duration::from_secs(3);
/// The start of the id of a task that is only known from a notification.
const NOTIFICATION_TASK: &str = "notif-";
const STARTUP_RECENCY: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AiProvider {
    Antigravity,
    ClaudeCode,
    ClaudeDesktop,
    Codex,
    ChatGptWeb,
    GeminiWeb,
    ClaudeWeb,
    Custom(String),
}

/// The colors of Antigravity's logo, from its feet up.
const ANTIGRAVITY: [u32; 4] = [0x3f8dff, 0x3dbd79, 0xfbbc04, 0xfc5a4b];
/// The colors of Gemini's logo, from its largest one round.
const GEMINI: [u32; 4] = [0x4a92ff, 0x2fc277, 0xfabc12, 0xf95f55];

impl AiProvider {
    pub fn from_slug(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "antigravity" | "agy" => Self::Antigravity,
            "claude-code" | "claude_code" | "claudecode" | "claude-cli" => Self::ClaudeCode,
            "claude-desktop" | "claude_desktop" | "claudedesktop" => Self::ClaudeDesktop,
            "codex" | "openai-codex" => Self::Codex,
            "chatgpt-web" | "chatgpt" => Self::ChatGptWeb,
            "gemini-web" | "gemini" => Self::GeminiWeb,
            "claude-web" | "claude.ai" => Self::ClaudeWeb,
            other => {
                let slug = if other.is_empty() { "ai" } else { other };
                Self::Custom(slug.to_owned())
            }
        }
    }

    pub fn slug(&self) -> String {
        match self {
            Self::Antigravity => "antigravity".into(),
            Self::ClaudeCode => "claude-code".into(),
            Self::ClaudeDesktop => "claude-desktop".into(),
            Self::Codex => "codex".into(),
            Self::ChatGptWeb => "chatgpt-web".into(),
            Self::GeminiWeb => "gemini-web".into(),
            Self::ClaudeWeb => "claude-web".into(),
            Self::Custom(s) => s.clone(),
        }
    }

    pub fn display_name(&self) -> String {
        match self {
            Self::Antigravity => "Antigravity".into(),
            Self::ClaudeCode => "Claude Code".into(),
            Self::ClaudeDesktop => "Claude Desktop".into(),
            Self::Codex => "Codex".into(),
            Self::ChatGptWeb => "ChatGPT".into(),
            Self::GeminiWeb => "Gemini".into(),
            Self::ClaudeWeb => "Claude.ai".into(),
            Self::Custom(s) => {
                let mut ch = s.chars();
                match ch.next() {
                    Some(first) => format!("{}{}", first.to_ascii_uppercase(), ch.as_str()),
                    None => "AI".into(),
                }
            }
        }
    }

    pub fn accent(&self) -> Color {
        match self {
            Self::Antigravity => rgb(ANTIGRAVITY[0]),
            Self::ClaudeCode | Self::ClaudeDesktop | Self::ClaudeWeb => rgb(0xf0845c),
            Self::Codex | Self::ChatGptWeb => rgb(0xffffff),
            Self::GeminiWeb => rgb(GEMINI[0]),
            Self::Custom(_) => rgb(0xb69cff),
        }
    }

    /// Its color at `t`, 0 to 1, along a list. Only Antigravity and Gemini have several.
    pub fn shade(&self, t: f32) -> Color {
        let colors = match self {
            Self::Antigravity => ANTIGRAVITY,
            Self::GeminiWeb => GEMINI,
            _ => return self.accent(),
        };
        let at = t.clamp(0.0, 1.0) * (colors.len() - 1) as f32;
        let i = (at as usize).min(colors.len() - 2);
        crate::theme::mix_rgb(rgb(colors[i]), rgb(colors[i + 1]), at - i as f32)
    }

    fn enabled(&self) -> bool {
        let cfg = settings().with(|s| s.live_activities);
        match self {
            Self::Antigravity => cfg.antigravity_enabled(),
            Self::ClaudeCode => cfg.claude_code_enabled(),
            Self::ClaudeDesktop => cfg.claude_desktop_enabled(),
            Self::Codex => cfg.codex_enabled(),
            Self::ChatGptWeb | Self::GeminiWeb | Self::ClaudeWeb => cfg.web_ai_enabled(),
            Self::Custom(_) => cfg.ai,
        }
    }

    fn sort_rank(&self) -> u8 {
        match self {
            Self::Antigravity => 0,
            Self::ClaudeCode => 1,
            Self::ClaudeDesktop => 2,
            Self::Codex => 3,
            Self::ChatGptWeb => 4,
            Self::GeminiWeb => 5,
            Self::ClaudeWeb => 6,
            Self::Custom(_) => 7,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiStepStatus {
    Pending,
    InProgress,
    Done,
    Skipped,
    Failed,
}

impl AiStepStatus {
    fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "in_progress" | "active" | "running" => Self::InProgress,
            "done" | "completed" | "complete" => Self::Done,
            "skipped" | "skip" => Self::Skipped,
            "failed" | "error" => Self::Failed,
            _ => Self::Pending,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiStep {
    pub title: String,
    pub status: AiStepStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputNeedKind {
    Question,
    Approval,
    PlanReview,
}

impl InputNeedKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Question => "Question",
            Self::Approval => "Approval needed",
            Self::PlanReview => "Plan review",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiTaskState {
    Working,
    NeedsInput { kind: InputNeedKind, prompt: String },
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiTask {
    pub provider: AiProvider,
    pub task_id: String,
    pub title: String,
    pub focus: String,
    pub cwd: Option<String>,
    pub state: AiTaskState,
    pub steps: Vec<AiStep>,
    pub pid: Option<u32>,
    pub tab_url: Option<String>,
    pub started_at: Instant,
    pub updated_at: Instant,
    pub completed_at: Option<Instant>,
    pub rev: u64,
}

impl AiTask {
    pub fn step_progress(&self) -> Option<(usize, usize)> {
        if self.steps.is_empty() {
            return None;
        }
        let done = self
            .steps
            .iter()
            .filter(|s| matches!(s.status, AiStepStatus::Done | AiStepStatus::Skipped))
            .count();
        Some((done, self.steps.len()))
    }

    pub fn current_step_title(&self) -> Option<&str> {
        self.steps
            .iter()
            .find(|s| s.status == AiStepStatus::InProgress)
            .or_else(|| {
                self.steps
                    .iter()
                    .find(|s| s.status == AiStepStatus::Pending)
            })
            .map(|s| s.title.as_str())
    }

    pub fn needs_input(&self) -> bool {
        matches!(self.state, AiTaskState::NeedsInput { .. })
    }
}

#[derive(Clone, PartialEq)]
pub struct AiProviderPill {
    pub slug: String,
    pub label: String,
    pub accent: Color,
    /// Whether any of its sessions waits for an answer.
    pub needs_input: bool,
    /// Of the session in front:
    pub front: String,
    pub asks: bool,
    pub done: bool,
    /// "2/5", if it has a list of steps.
    pub steps: Option<String>,
    pub since: Instant,
    pub peek_token: String,
    pub peek_text: Option<String>,
    pub session_key: String,
}

struct Store {
    tasks: Signal<Vec<AiTask>>,
    prune_owners: RefCell<HashMap<String, Owner>>,
    watchdog_owner: RefCell<Option<Owner>>,
    rev: Cell<u64>,
    demo_mode: Cell<bool>,
}

thread_local! {
    static STORE: Cell<Option<&'static Store>> = const { Cell::new(None) };
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

fn store() -> &'static Store {
    STORE.with(|cell| {
        if let Some(s) = cell.get() {
            return s;
        }
        let (s, _) = create_root(|| {
            Box::leak(Box::new(Store {
                tasks: signal(Vec::new()),
                prune_owners: RefCell::new(HashMap::new()),
                watchdog_owner: RefCell::new(None),
                rev: Cell::new(1),
                demo_mode: Cell::new(false),
            })) as &'static Store
        });
        cell.set(Some(s));
        s
    })
}

fn task_key(provider: &AiProvider, task_id: &str) -> String {
    format!("{}:{}", provider.slug(), task_id)
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

fn truncate_line(s: &str, max_chars: usize) -> String {
    let single = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = single.chars().count();
    if count <= max_chars {
        single
    } else {
        let mut out: String = single.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Initializes all zero-idle AI collectors and retention effects once.
pub fn install() {
    if INSTALLED.with(|c| c.replace(true)) {
        return;
    }
    let st = store();

    // 1. Prune expired Done tasks immediately when the Live Activity island closes.
    create_root(move || {
        let was_open = Cell::new(false);
        effect(move || {
            let open = panels::is_live_activity_any_open();
            if was_open.replace(open) && !open {
                prune_expired(Instant::now());
            }
        });
    });

    // 2. React immediately to Settings toggles.
    create_root(move || {
        effect(move || {
            let _ = settings().with(|s| s.live_activities);
            let drop_keys: Vec<String> = st.tasks.with_untracked(|list| {
                list.iter()
                    .filter(|t| !t.provider.enabled())
                    .map(|t| task_key(&t.provider, &t.task_id))
                    .collect()
            });
            for k in drop_keys {
                remove_by_key(&k);
            }
        });
    });

    // 3. Antigravity transcript watcher (`inotify`, 0% idle).
    let to_agy = ui_channel(move |events: Vec<ParsedEvent>| {
        for ev in events {
            apply_event(ev, Instant::now());
        }
    });
    spawn_antigravity_watcher(move |evs| to_agy.send(evs));

    // 4. Codex rollout JSONL watcher (`inotify`, 0% idle).
    let to_codex = ui_channel(move |events: Vec<ParsedEvent>| {
        for ev in events {
            apply_event(ev, Instant::now());
        }
    });
    spawn_codex_watcher(move |evs| to_codex.send(evs));

    // 5. Claude Desktop logs watcher (`inotify`, 0% idle).
    let to_claude_desk = ui_channel(move |ev: ParsedEvent| {
        if has_desktop_session() {
            return;
        }
        apply_event(ev, Instant::now());
    });
    spawn_claude_desktop_log_watcher(move |ev| to_claude_desk.send(ev));

    // 6. Claude Code todos watcher (`inotify`, 0% idle).
    let to_claude_todo = ui_channel(move |ev: ParsedEvent| {
        apply_event(ev, Instant::now());
    });
    spawn_claude_todos_watcher(move |ev| to_claude_todo.send(ev));

    // 7. Zen Web AI tab poller (only active while a Zen window is open).
    start_web_ai_poller();
}

/// CLI entrypoint for `shoji-bar-4 ai-hook <provider>`: reads JSON from stdin, stamps `provider`
/// and `pid`, sends `ai-event <json>` to the running shell socket, and always exits 0 so hooks
/// never interrupt Claude Code or Codex.
pub fn run_hook(provider: &str) -> i32 {
    let mut raw = String::new();
    if io::stdin().read_to_string(&mut raw).is_err() || raw.trim().is_empty() {
        return 0;
    }
    let Ok(mut val) = serde_json::from_str::<Value>(raw.trim()) else {
        return 0;
    };
    if let Some(obj) = val.as_object_mut() {
        let entrypoint = std::env::var("CLAUDE_CODE_ENTRYPOINT").ok();
        let label = hook_provider(provider, entrypoint.as_deref(), || {
            let ppid = unsafe { libc::getppid() };
            read_ancestor_comms(u32::try_from(ppid).unwrap_or(0))
        });
        obj.entry("provider".to_owned())
            .or_insert_with(|| Value::String(label.to_owned()));
        if !obj.contains_key("pid") {
            let ppid = unsafe { libc::getppid() };
            if ppid > 1 {
                obj.insert("pid".to_owned(), Value::Number((ppid as u64).into()));
            }
        }
    }
    let Ok(compact) = serde_json::to_string(&val) else {
        return 0;
    };
    let line = format!("ai-event {compact}");

    let mut candidates = vec![crate::ipc::socket()];
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    if let Ok(rd) = fs::read_dir(&dir) {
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
                let _ = io::BufRead::read_line(&mut io::BufReader::new(stream), &mut reply);
                break;
            }
        }
    }
    0
}

/// Claude Desktop runs Claude Code inside of it, so the hooks of Claude Code run for both. The
/// session is the desktop app's when that started it.
fn hook_provider<'a>(
    provider: &'a str,
    entrypoint: Option<&str>,
    ancestors: impl FnOnce() -> Vec<String>,
) -> &'a str {
    if provider != "claude-code" {
        return provider;
    }
    let desktop = match entrypoint.filter(|e| !e.is_empty()) {
        Some(e) => e == "claude-desktop",
        None => ancestors().iter().any(|c| c.contains("claude-desktop")),
    };
    if desktop { "claude-desktop" } else { provider }
}

/// A change to the checklist that names steps by their place, as the task list of Claude Desktop
/// sends it.
#[derive(Clone, Debug, Default, PartialEq)]
struct StepMove {
    advance: bool,
    /// From 1.
    done: Vec<usize>,
    start: Option<usize>,
}

impl StepMove {
    fn apply(&self, steps: &mut [AiStep]) {
        for n in &self.done {
            if let Some(s) = n.checked_sub(1).and_then(|i| steps.get_mut(i)) {
                s.status = AiStepStatus::Done;
            }
        }
        if self.advance {
            for s in steps
                .iter_mut()
                .filter(|s| s.status == AiStepStatus::InProgress)
            {
                s.status = AiStepStatus::Done;
            }
            if let Some(s) = steps.iter_mut().find(|s| s.status == AiStepStatus::Pending) {
                s.status = AiStepStatus::InProgress;
            }
        }
        if let Some(s) = self
            .start
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| steps.get_mut(i))
        {
            s.status = AiStepStatus::InProgress;
        }
    }
}

#[derive(Clone, Debug)]
struct ParsedEvent {
    provider: AiProvider,
    task_id: String,
    title: Option<String>,
    focus: Option<String>,
    cwd: Option<String>,
    state: Option<AiTaskState>,
    steps: Option<Vec<AiStep>>,
    step_move: Option<StepMove>,
    pid: Option<u32>,
    tab_url: Option<String>,
    remove: bool,
}

impl ParsedEvent {
    fn new(provider: AiProvider, task_id: impl Into<String>) -> Self {
        Self {
            provider,
            task_id: task_id.into(),
            title: None,
            focus: None,
            cwd: None,
            state: None,
            steps: None,
            step_move: None,
            pid: None,
            tab_url: None,
            remove: false,
        }
    }
}

/// One session of Claude is one task, whichever of its watchers saw it: once it is known to be the
/// desktop app's it stays that, and what its notifications said is dropped.
fn join_claude_session(ev: &mut ParsedEvent) {
    if !matches!(
        ev.provider,
        AiProvider::ClaudeCode | AiProvider::ClaudeDesktop
    ) {
        return;
    }
    let st = store();
    let known = st.tasks.with_untracked(|list| {
        list.iter()
            .find(|t| {
                t.task_id == ev.task_id
                    && matches!(
                        t.provider,
                        AiProvider::ClaudeCode | AiProvider::ClaudeDesktop
                    )
            })
            .map(|t| t.provider.clone())
    });
    match known {
        Some(AiProvider::ClaudeDesktop) => ev.provider = AiProvider::ClaudeDesktop,
        Some(AiProvider::ClaudeCode) if ev.provider == AiProvider::ClaudeDesktop => {
            cancel_prune(&task_key(&AiProvider::ClaudeCode, &ev.task_id));
            st.tasks.update(|list| {
                for t in list.iter_mut().filter(|t| t.task_id == ev.task_id) {
                    t.provider = AiProvider::ClaudeDesktop;
                }
            });
        }
        _ => {}
    }
    if ev.provider == AiProvider::ClaudeDesktop && !ev.task_id.starts_with(NOTIFICATION_TASK) {
        remove_desktop_notifications();
    }
}

fn remove_desktop_notifications() {
    let keys: Vec<String> = store().tasks.with_untracked(|list| {
        list.iter()
            .filter(|t| {
                t.provider == AiProvider::ClaudeDesktop && t.task_id.starts_with(NOTIFICATION_TASK)
            })
            .map(|t| task_key(&t.provider, &t.task_id))
            .collect()
    });
    for k in keys {
        remove_by_key(&k);
    }
}

/// The desktop app has a session here that its hooks report on, so its notifications say nothing new.
fn has_desktop_session() -> bool {
    store().tasks.with_untracked(|list| {
        list.iter().any(|t| {
            t.provider == AiProvider::ClaudeDesktop && !t.task_id.starts_with(NOTIFICATION_TASK)
        })
    })
}

fn apply_event(mut ev: ParsedEvent, now: Instant) {
    join_claude_session(&mut ev);
    if !ev.provider.enabled() {
        return;
    }
    let key = task_key(&ev.provider, &ev.task_id);
    if ev.remove {
        remove_by_key(&key);
        return;
    }

    let st = store();
    let rev = st.rev.get();
    st.rev.set(rev + 1);
    let mut arm_prune = false;

    st.tasks.update(|list| {
        if let Some(existing) = list
            .iter_mut()
            .find(|t| t.provider == ev.provider && t.task_id == ev.task_id)
        {
            if let Some(title) = ev.title
                && !title.trim().is_empty()
            {
                existing.title = title;
            }
            if let Some(focus) = ev.focus {
                existing.focus = focus;
            }
            if ev.cwd.is_some() {
                existing.cwd = ev.cwd;
            }
            if let Some(steps) = ev.steps {
                existing.steps = steps;
            }
            if let Some(m) = ev.step_move {
                m.apply(&mut existing.steps);
            }
            if ev.pid.is_some() {
                existing.pid = ev.pid;
            }
            if ev.tab_url.is_some() {
                existing.tab_url = ev.tab_url;
            }
            if let Some(state) = ev.state {
                let was_done = matches!(existing.state, AiTaskState::Done);
                let is_done = matches!(state, AiTaskState::Done);
                existing.state = state;
                if is_done {
                    existing.completed_at = existing.completed_at.or(Some(now));
                    if !was_done {
                        arm_prune = true;
                    }
                } else {
                    existing.completed_at = None;
                }
            }
            existing.updated_at = now;
            existing.rev = rev;
        } else {
            let state = ev.state.unwrap_or(AiTaskState::Working);
            let is_done = matches!(state, AiTaskState::Done);
            let title = ev
                .title
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    ev.cwd.as_deref().and_then(|p| {
                        Path::new(p)
                            .file_name()
                            .map(|f| f.to_string_lossy().into_owned())
                    })
                })
                .unwrap_or_else(|| ev.provider.display_name());
            list.push(AiTask {
                provider: ev.provider,
                task_id: ev.task_id,
                title,
                focus: ev.focus.unwrap_or_default(),
                cwd: ev.cwd,
                state,
                steps: ev.steps.unwrap_or_default(),
                pid: ev.pid,
                tab_url: ev.tab_url,
                started_at: now,
                updated_at: now,
                completed_at: is_done.then_some(now),
                rev,
            });
            if is_done {
                arm_prune = true;
            }
        }
    });

    if arm_prune {
        schedule_prune(&key);
    } else {
        cancel_prune(&key);
    }
    ensure_watchdog();
}

fn remove_by_key(key: &str) {
    cancel_prune(key);
    let st = store();
    st.tasks
        .update(|list| list.retain(|t| task_key(&t.provider, &t.task_id) != key));
    if st.tasks.with_untracked(Vec::is_empty) {
        stop_watchdog();
    }
}

fn cancel_prune(key: &str) {
    if let Some(o) = store().prune_owners.borrow_mut().remove(key) {
        o.dispose();
    }
}

fn schedule_prune(key: &str) {
    let key_owned = key.to_owned();
    let key_store = key_owned.clone();
    let (_, owner) = create_root(move || {
        set_timeout(DONE_HOLD + Duration::from_millis(100), move || {
            store().prune_owners.borrow_mut().remove(&key_owned);
            prune_expired(Instant::now());
        });
    });
    if let Some(old) = store().prune_owners.borrow_mut().insert(key_store, owner) {
        old.dispose();
    }
}

fn stop_watchdog() {
    if let Some(o) = store().watchdog_owner.borrow_mut().take() {
        o.dispose();
    }
}

fn schedule_watchdog_tick() {
    let st = store();
    if st.demo_mode.get() || st.tasks.with_untracked(Vec::is_empty) {
        stop_watchdog();
        return;
    }
    let (_, owner) = create_root(|| {
        set_timeout(WATCHDOG_INTERVAL, || {
            store().watchdog_owner.borrow_mut().take();
            prune_expired(Instant::now());
            schedule_watchdog_tick();
        });
    });
    if let Some(old) = st.watchdog_owner.borrow_mut().replace(owner) {
        old.dispose();
    }
}

fn ensure_watchdog() {
    let st = store();
    if st.demo_mode.get() || st.watchdog_owner.borrow().is_some() {
        return;
    }
    if st.tasks.with_untracked(Vec::is_empty) {
        return;
    }
    schedule_watchdog_tick();
}

fn prune_expired(now: Instant) {
    let st = store();
    if st.demo_mode.get() {
        return;
    }
    let panel_open = panels::is_live_activity_any_open();
    let drop_keys: Vec<String> = st.tasks.with_untracked(|list| {
        list.iter()
            .filter_map(|t| {
                // Dead CLI process check.
                if let Some(pid) = t.pid
                    && matches!(
                        t.provider,
                        AiProvider::ClaudeCode
                            | AiProvider::ClaudeDesktop
                            | AiProvider::Codex
                            | AiProvider::Custom(_)
                    )
                    && !Path::new(&format!("/proc/{pid}")).exists()
                    && !matches!(t.state, AiTaskState::Done)
                {
                    return Some(task_key(&t.provider, &t.task_id));
                }
                match t.state {
                    AiTaskState::Done => {
                        if panel_open {
                            return None;
                        }
                        if t.completed_at
                            .is_some_and(|c| now.saturating_duration_since(c) >= DONE_HOLD)
                        {
                            return Some(task_key(&t.provider, &t.task_id));
                        }
                    }
                    AiTaskState::Working => {
                        if !matches!(
                            t.provider,
                            AiProvider::ChatGptWeb | AiProvider::GeminiWeb | AiProvider::ClaudeWeb
                        ) && now.saturating_duration_since(t.updated_at) >= STALE_AFTER
                        {
                            return Some(task_key(&t.provider, &t.task_id));
                        }
                    }
                    // What only a notification said is never taken back, so it doesn't stay for good.
                    AiTaskState::NeedsInput { .. } => {
                        if t.task_id.starts_with(NOTIFICATION_TASK)
                            && now.saturating_duration_since(t.updated_at) >= STALE_AFTER
                        {
                            return Some(task_key(&t.provider, &t.task_id));
                        }
                    }
                }
                None
            })
            .collect()
    });
    for k in drop_keys {
        remove_by_key(&k);
    }
    if st.tasks.with_untracked(Vec::is_empty) {
        stop_watchdog();
    }
}

/// Parses Claude Code or Codex hook payloads arriving via `ai-event <json>`.
pub fn ingest_hook_json(raw: &str) -> Result<(), String> {
    let val: Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid ai-event json: {e}"))?;
    let provider_str = val
        .get("provider")
        .and_then(Value::as_str)
        .unwrap_or("claude-code");
    let provider = AiProvider::from_slug(provider_str);
    let now = Instant::now();
    if let Some(ev) = parse_hook_value(&provider, &val) {
        apply_event(ev, now);
    }
    Ok(())
}

fn parse_hook_value(provider: &AiProvider, val: &Value) -> Option<ParsedEvent> {
    let session_id = val
        .get("session_id")
        .or_else(|| val.get("thread-id"))
        .or_else(|| val.get("task_id"))
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_owned();
    let cwd = val
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let pid = val.get("pid").and_then(Value::as_u64).map(|p| p as u32);
    let title_from_cwd = cwd.as_deref().and_then(|p| {
        Path::new(p)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
    });

    // Codex `notify` CLI schema uses `type: "agent-turn-complete"`.
    if let Some(ty) = val.get("type").and_then(Value::as_str)
        && ty == "agent-turn-complete"
    {
        let mut ev = ParsedEvent::new(provider.clone(), session_id);
        ev.cwd = cwd;
        ev.pid = pid;
        ev.title = title_from_cwd;
        ev.focus = val
            .get("last-assistant-message")
            .and_then(Value::as_str)
            .map(|s| truncate_line(s, 72))
            .or_else(|| Some("Turn finished".into()));
        ev.state = Some(AiTaskState::Done);
        return Some(ev);
    }

    let hook_name = val
        .get("hook_event_name")
        .or_else(|| val.get("event"))
        .and_then(Value::as_str)
        .unwrap_or("");

    let mut ev = ParsedEvent::new(provider.clone(), session_id);
    ev.cwd = cwd;
    ev.pid = pid;
    ev.title = title_from_cwd;

    match hook_name {
        "UserPromptSubmit" => {
            ev.state = Some(AiTaskState::Working);
            ev.focus = val
                .get("prompt")
                .and_then(Value::as_str)
                .map(|p| truncate_line(p, 72))
                .or_else(|| Some("Thinking…".into()));
        }
        "PreToolUse" => {
            let tool = val.get("tool_name").and_then(Value::as_str).unwrap_or("");
            let input = val.get("tool_input");
            if tool == "TodoWrite"
                && let Some(todos) = input.and_then(|v| v.get("todos")).and_then(Value::as_array)
            {
                ev.steps = Some(parse_todo_steps(todos));
                ev.state = Some(AiTaskState::Working);
                ev.focus = Some("Updating checklist…".into());
            } else if tool.ends_with("__update_plan") {
                match input.and_then(|v| v.get("items")).and_then(Value::as_array) {
                    Some(items) => ev.steps = Some(parse_todo_steps(items)),
                    None => {
                        let place = |v: &Value| v.as_u64().map(|n| n as usize);
                        ev.step_move = input.map(|v| StepMove {
                            advance: v.get("advance").and_then(Value::as_bool).unwrap_or(false),
                            done: v
                                .get("done")
                                .and_then(Value::as_array)
                                .map(|a| a.iter().filter_map(place).collect())
                                .unwrap_or_default(),
                            start: v.get("start").and_then(place),
                        });
                    }
                }
                ev.state = Some(AiTaskState::Working);
            } else if tool == "ExitPlanMode" {
                ev.state = Some(AiTaskState::NeedsInput {
                    kind: InputNeedKind::PlanReview,
                    prompt: "A plan is ready for you to review".into(),
                });
            } else if tool == "AskUserQuestion" {
                let prompt = input
                    .and_then(|v| v.get("questions"))
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                    .and_then(|q| q.get("question"))
                    .and_then(Value::as_str)
                    .or_else(|| {
                        input
                            .and_then(|v| v.get("question"))
                            .and_then(Value::as_str)
                    })
                    .unwrap_or("Waiting for your answer");
                ev.state = Some(AiTaskState::NeedsInput {
                    kind: InputNeedKind::Question,
                    prompt: truncate_line(prompt, 160),
                });
                ev.focus = Some("Question waiting".into());
            } else if !tool.is_empty() {
                ev.state = Some(AiTaskState::Working);
                ev.focus = Some(describe_tool_call(tool, input));
            } else {
                ev.state = Some(AiTaskState::Working);
            }
        }
        "PostToolUse" => {
            ev.state = Some(AiTaskState::Working);
            let tool = val.get("tool_name").and_then(Value::as_str).unwrap_or("");
            if tool.ends_with("__update_plan") {
                // The step says more than the tool does.
            } else if tool == "AskUserQuestion" || tool == "ExitPlanMode" {
                ev.focus = Some("Continuing…".into());
            } else if !tool.is_empty() {
                ev.focus = Some(format!("Finished {tool}"));
            }
        }
        "Notification" => {
            let ntype = val
                .get("notification_type")
                .and_then(Value::as_str)
                .unwrap_or("");
            let msg = val
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Waiting for input");
            if ntype == "permission_prompt"
                || msg.to_ascii_lowercase().contains("permission")
                || msg.to_ascii_lowercase().contains("approve")
            {
                ev.state = Some(AiTaskState::NeedsInput {
                    kind: InputNeedKind::Approval,
                    prompt: truncate_line(msg, 160),
                });
                ev.focus = Some("Approval needed".into());
            } else if ntype == "idle_prompt" {
                ev.state = Some(AiTaskState::Done);
                ev.focus = Some("Ready".into());
            } else {
                ev.state = Some(AiTaskState::NeedsInput {
                    kind: InputNeedKind::Question,
                    prompt: truncate_line(msg, 160),
                });
                ev.focus = Some("Waiting for input".into());
            }
        }
        // A helper that finished, while the session goes on: `SubagentStop` says nothing here.
        "Stop" => {
            ev.state = Some(AiTaskState::Done);
            ev.focus = Some("Done".into());
        }
        _ => return None,
    }
    Some(ev)
}

fn decode_arg(v: &Value) -> Value {
    match v {
        Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or_else(|_| v.clone()),
        other => other.clone(),
    }
}

fn describe_tool_call(tool: &str, input: Option<&Value>) -> String {
    let hint = input.and_then(|v| {
        v.get("toolSummary")
            .or_else(|| v.get("description"))
            .or_else(|| v.get("command"))
            .or_else(|| v.get("file_path"))
            .or_else(|| v.get("Path"))
            .map(decode_arg)
    });
    match hint.as_ref().and_then(Value::as_str) {
        Some(h) if !h.trim().is_empty() => {
            let short = if h.contains('/') && !h.contains(' ') {
                Path::new(h)
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_else(|| h.to_owned())
            } else {
                truncate_line(h, 48)
            };
            format!("{tool}: {short}")
        }
        _ => format!("Running {tool}"),
    }
}

fn parse_todo_steps(arr: &[Value]) -> Vec<AiStep> {
    arr.iter()
        .filter_map(|item| {
            let title = item
                .get("content")
                .or_else(|| item.get("title"))
                .or_else(|| item.get("step"))
                .and_then(Value::as_str)?
                .trim();
            if title.is_empty() {
                return None;
            }
            let status = item
                .get("status")
                .and_then(Value::as_str)
                .map(AiStepStatus::from_str)
                .unwrap_or(AiStepStatus::Pending);
            Some(AiStep {
                title: title.to_owned(),
                status,
            })
        })
        .collect()
}

/// Parses generic `shoji-bar-4 msg ai json '<JSON>'` updates.
pub fn ingest_ipc_json(raw: &str) -> Result<String, String> {
    let val: Value = serde_json::from_str(raw).map_err(|e| format!("invalid json: {e}"))?;
    let provider_str = val
        .get("provider")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or("missing string field 'provider'")?;
    let task_id = val
        .get("task_id")
        .or_else(|| val.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_owned();
    let mut ev = ParsedEvent::new(AiProvider::from_slug(provider_str), task_id);
    ev.title = val.get("title").and_then(Value::as_str).map(str::to_owned);
    ev.focus = val.get("focus").and_then(Value::as_str).map(str::to_owned);
    ev.cwd = val.get("cwd").and_then(Value::as_str).map(str::to_owned);
    ev.pid = val.get("pid").and_then(Value::as_u64).map(|p| p as u32);
    ev.tab_url = val.get("url").and_then(Value::as_str).map(str::to_owned);
    if let Some(arr) = val.get("steps").and_then(Value::as_array) {
        ev.steps = Some(parse_todo_steps(arr));
    }
    let state_str = val
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("working")
        .to_ascii_lowercase();
    ev.state = Some(match state_str.as_str() {
        "done" | "complete" | "completed" => AiTaskState::Done,
        "needs_input" | "question" => AiTaskState::NeedsInput {
            kind: InputNeedKind::Question,
            prompt: val
                .get("prompt")
                .or_else(|| val.get("question"))
                .and_then(Value::as_str)
                .unwrap_or("Waiting for input")
                .to_owned(),
        },
        "approval" => AiTaskState::NeedsInput {
            kind: InputNeedKind::Approval,
            prompt: val
                .get("prompt")
                .and_then(Value::as_str)
                .unwrap_or("Approval needed")
                .to_owned(),
        },
        "plan_review" => AiTaskState::NeedsInput {
            kind: InputNeedKind::PlanReview,
            prompt: val
                .get("prompt")
                .and_then(Value::as_str)
                .unwrap_or("Plan ready for review")
                .to_owned(),
        },
        _ => AiTaskState::Working,
    });
    let key = task_key(&ev.provider, &ev.task_id);
    apply_event(ev, Instant::now());
    Ok(key)
}

/// Captures Claude Desktop and Zen Web AI notifications (e.g. "response ready" / "needs input").
pub fn ingest_notification(n: &Notification) {
    let app = n.app_name.to_ascii_lowercase();
    let entry = n
        .desktop_entry
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let summary = n.summary.trim();
    let body = n.body_text();
    let combined = format!("{summary} {body}").to_ascii_lowercase();

    let provider =
        if entry.contains("com.anthropic.claude") || app == "claude" || app == "claude desktop" {
            if has_desktop_session() {
                return;
            }
            AiProvider::ClaudeDesktop
        } else if app.contains("zen") || entry.contains("zen") {
            if combined.contains("chatgpt") {
                AiProvider::ChatGptWeb
            } else if combined.contains("claude.ai") || combined.contains("claude") {
                AiProvider::ClaudeWeb
            } else if combined.contains("gemini") {
                AiProvider::GeminiWeb
            } else {
                return;
            }
        } else {
            return;
        };

    let needs_input = combined.contains('?')
        || combined.contains("permission")
        || combined.contains("approve")
        || combined.contains("input")
        || combined.contains("review");

    let mut ev = ParsedEvent::new(provider.clone(), format!("{NOTIFICATION_TASK}{}", n.id));
    ev.title = Some(if summary.is_empty() {
        provider.display_name()
    } else {
        truncate_line(summary, 52)
    });
    ev.focus = Some(truncate_line(&body, 72));
    ev.state = Some(if needs_input {
        AiTaskState::NeedsInput {
            kind: InputNeedKind::Question,
            prompt: truncate_line(if body.is_empty() { summary } else { &body }, 160),
        }
    } else {
        AiTaskState::Done
    });
    apply_event(ev, Instant::now());
}

/// Takes back what notifications that are gone said.
pub fn notifications_gone(live: impl Fn(u32) -> bool) {
    let keys: Vec<String> = store().tasks.with_untracked(|list| {
        list.iter()
            .filter(|t| {
                t.task_id
                    .strip_prefix(NOTIFICATION_TASK)
                    .and_then(|id| id.parse().ok())
                    .is_some_and(|id: u32| !live(id))
            })
            .map(|t| task_key(&t.provider, &t.task_id))
            .collect()
    });
    for k in keys {
        remove_by_key(&k);
    }
}

pub fn remove_provider(slug: &str) {
    let target = AiProvider::from_slug(slug);
    let keys: Vec<String> = store().tasks.with_untracked(|list| {
        list.iter()
            .filter(|t| t.provider == target)
            .map(|t| task_key(&t.provider, &t.task_id))
            .collect()
    });
    for k in keys {
        remove_by_key(&k);
    }
}

pub fn remove_task(provider_slug: &str, task_id: &str) {
    let target = AiProvider::from_slug(provider_slug);
    remove_by_key(&task_key(&target, task_id));
}

pub fn clear_all() {
    let st = store();
    for (_, o) in st.prune_owners.borrow_mut().drain() {
        o.dispose();
    }
    stop_watchdog();
    st.tasks.set(Vec::new());
}

pub fn active_task_count() -> usize {
    store().tasks.with_untracked(Vec::len)
}

pub fn list_json() -> String {
    let arr: Vec<Value> = store().tasks.with_untracked(|list| {
        list.iter()
            .map(|t| {
                let (state_str, prompt) = match &t.state {
                    AiTaskState::Working => ("working", Value::Null),
                    AiTaskState::NeedsInput { prompt, .. } => {
                        ("needs_input", Value::String(prompt.clone()))
                    }
                    AiTaskState::Done => ("done", Value::Null),
                };
                let step = t
                    .step_progress()
                    .map(|(d, n)| Value::String(format!("{d}/{n}")))
                    .unwrap_or(Value::Null);
                serde_json::json!({
                    "provider": t.provider.slug(),
                    "task_id": t.task_id,
                    "title": t.title,
                    "state": state_str,
                    "focus": t.focus,
                    "step": step,
                    "prompt": prompt,
                })
            })
            .collect()
    });
    serde_json::Value::Array(arr).to_string()
}

/// The sessions of every provider, the ones that started first at the front.
fn sessions() -> Vec<(AiProvider, Vec<AiTask>)> {
    let mut grouped: Vec<(AiProvider, Vec<AiTask>)> = Vec::new();
    for task in store().tasks.get() {
        if !task.provider.enabled() {
            continue;
        }
        if let Some((_, bucket)) = grouped.iter_mut().find(|(p, _)| *p == task.provider) {
            bucket.push(task);
        } else {
            grouped.push((task.provider.clone(), vec![task]));
        }
    }
    grouped.sort_by_key(|(p, _)| (p.sort_rank(), p.slug()));
    for (_, tasks) in &mut grouped {
        tasks.sort_by(|a, b| (a.started_at, &a.task_id).cmp(&(b.started_at, &b.task_id)));
    }
    grouped
}

fn pill_id(provider: &AiProvider) -> String {
    format!("ai:{}", provider.slug())
}

/// What is behind each pill.
pub fn stacks() -> Vec<Stack> {
    sessions()
        .into_iter()
        .map(|(provider, tasks)| {
            let entries = tasks
                .into_iter()
                .map(|t| Entry {
                    id: t.task_id,
                    news: match t.state {
                        AiTaskState::NeedsInput { prompt, .. } => Some(News::Asks(prompt)),
                        AiTaskState::Done => Some(News::Finished),
                        AiTaskState::Working => None,
                    },
                })
                .collect();
            (pill_id(&provider), entries)
        })
        .collect()
}

/// The session a pill shows if nobody chose one: what waits for an answer, or else what works,
/// rather with steps to tell of, and the newest of those.
fn natural(tasks: &[AiTask]) -> Option<&AiTask> {
    tasks
        .iter()
        .find(|t| t.needs_input())
        .or_else(|| {
            tasks
                .iter()
                .filter(|t| matches!(t.state, AiTaskState::Working))
                .max_by_key(|t| (!t.steps.is_empty(), t.started_at))
        })
        .or(tasks.first())
}

pub fn provider_pills() -> Vec<AiProviderPill> {
    sessions()
        .iter()
        .filter_map(|(provider, tasks)| {
            let front = pill_stack::chosen(&pill_id(provider));
            pill_of(provider, tasks, front.as_deref())
        })
        .collect()
}

/// The pill of `slug` with its session `front`.
pub fn pill_with(slug: &str, front: &str) -> Option<AiProviderPill> {
    sessions()
        .iter()
        .find(|(p, _)| p.slug() == slug)
        .and_then(|(p, tasks)| pill_of(p, tasks, Some(front)))
}

fn pill_of(
    provider: &AiProvider,
    tasks: &[AiTask],
    front: Option<&str>,
) -> Option<AiProviderPill> {
    let shown = tasks
        .iter()
        .find(|t| Some(t.task_id.as_str()) == front)
        .or_else(|| natural(tasks))?;
    let slug = provider.slug();
    let steps = shown.step_progress().map(|(d, n)| format!("{d}/{n}"));
    let asks = shown.needs_input();
    let done = matches!(shown.state, AiTaskState::Done);
    let peek_text = if let AiTaskState::NeedsInput { kind, .. } = &shown.state {
        format!("{} · {}", provider.display_name(), kind.label())
    } else if done {
        format!("{} · Done", shown.title)
    } else if let Some(step) = shown.current_step_title() {
        truncate_line(step, 38)
    } else if !shown.focus.is_empty() {
        truncate_line(&shown.focus, 38)
    } else {
        shown.title.clone()
    };
    let says = if asks {
        format!("ask:{}", shown.rev)
    } else if done {
        "done".into()
    } else {
        steps.clone().unwrap_or_else(|| shown.title.clone())
    };
    let mut session_parts: Vec<&str> = tasks.iter().map(|t| t.task_id.as_str()).collect();
    session_parts.sort_unstable();
    Some(AiProviderPill {
        label: provider.display_name(),
        // Always its own color: that it asks or is done shows in other ways.
        accent: provider.accent(),
        needs_input: tasks.iter().any(AiTask::needs_input),
        front: shown.task_id.clone(),
        asks,
        done,
        steps,
        since: shown.started_at,
        peek_token: format!("ai:{slug}:{}:{says}", shown.task_id),
        peek_text: Some(peek_text),
        session_key: session_parts.join(","),
        slug,
    })
}

pub fn tasks_for_provider(slug: &str) -> Vec<AiTask> {
    let target = AiProvider::from_slug(slug);
    let mut tasks: Vec<AiTask> = store().tasks.with(|list| {
        list.iter()
            .filter(|t| t.provider == target)
            .cloned()
            .collect()
    });
    tasks.sort_by_key(|t| {
        let rank = match t.state {
            AiTaskState::NeedsInput { .. } => 0u8,
            AiTaskState::Working => 1u8,
            AiTaskState::Done => 2u8,
        };
        (rank, std::cmp::Reverse(t.updated_at))
    });
    tasks
}

pub fn focus_provider(slug: &str) {
    let tasks = tasks_for_provider(slug);
    if let Some(t) = tasks.first() {
        focus_task(t);
    } else {
        focus_app_fallback(&AiProvider::from_slug(slug), None, None);
    }
}

pub fn focus_task(task: &AiTask) {
    match task.provider {
        AiProvider::ChatGptWeb | AiProvider::GeminiWeb | AiProvider::ClaudeWeb => {
            crate::browser_bridge::activate_tab_by_url_or_title(
                &task.title,
                task.tab_url.as_deref(),
            );
            return;
        }
        AiProvider::Antigravity => {
            focus_app_fallback(&task.provider, Some(&task.title), task.cwd.as_deref());
        }
        AiProvider::ClaudeDesktop => {
            focus_app_fallback(&task.provider, Some(&task.title), None);
        }
        AiProvider::ClaudeCode | AiProvider::Codex | AiProvider::Custom(_) => {
            if !focus_terminal_for_task(task) {
                focus_app_fallback(&task.provider, Some(&task.title), task.cwd.as_deref());
            }
        }
    }
}

fn focus_terminal_for_task(task: &AiTask) -> bool {
    let needle = match task.provider {
        AiProvider::ClaudeCode => "claude",
        AiProvider::Codex => "codex",
        _ => "",
    };
    focus_terminal_at(task.cwd.as_deref(), needle, task.pid)
}

/// Shows the terminal that most likely has something in it: by the folder, by a word in its title
/// and by the process that runs there.
pub fn focus_terminal_at(cwd: Option<&str>, prov_needle: &str, pid: Option<u32>) -> bool {
    let terminals = [
        "ghostty",
        "kitty",
        "alacritty",
        "foot",
        "wezterm",
        "konsole",
        "org.kde.konsole",
    ];
    let all = toplevels().all();
    let cwd_base = cwd
        .and_then(|p| Path::new(p).file_name())
        .map(|f| f.to_string_lossy().to_ascii_lowercase());
    let ancestor_comms = pid.map(read_ancestor_comms).unwrap_or_default();

    let best = all
        .iter()
        .filter(|t| {
            let id = t.app_id.to_ascii_lowercase();
            terminals.iter().any(|term| id.contains(term))
        })
        .max_by_key(|t| {
            let id = t.app_id.to_ascii_lowercase();
            let title = t.title.to_ascii_lowercase();
            let mut score = 0i32;
            if let Some(ref base) = cwd_base
                && !base.is_empty()
                && title.contains(base)
            {
                score += 60;
            }
            if !prov_needle.is_empty() && title.contains(prov_needle) {
                score += 40;
            }
            if ancestor_comms
                .iter()
                .any(|c| id.contains(c) || c.contains(&id))
            {
                score += 25;
            }
            if !t.minimized {
                score += 5;
            }
            score
        });

    if let Some(win) = best {
        if win.minimized {
            drop(win.set_minimized(false));
        }
        drop(win.activate());
        true
    } else {
        false
    }
}

fn focus_app_fallback(provider: &AiProvider, title: Option<&str>, cwd: Option<&str>) {
    let all = toplevels().all();
    let needle = match provider {
        AiProvider::Antigravity => "antigravity",
        AiProvider::ClaudeDesktop => "claude",
        AiProvider::ChatGptWeb | AiProvider::GeminiWeb | AiProvider::ClaudeWeb => "zen",
        _ => "",
    };
    let cwd_base = cwd
        .and_then(|p| Path::new(p).file_name())
        .map(|f| f.to_string_lossy().to_ascii_lowercase());
    let title_low = title.map(|t| t.to_ascii_lowercase()).unwrap_or_default();

    let best = all
        .iter()
        .filter(|t| {
            let id = t.app_id.to_ascii_lowercase();
            let wt = t.title.to_ascii_lowercase();
            !needle.is_empty() && (id.contains(needle) || wt.contains(needle))
        })
        .max_by_key(|t| {
            let wt = t.title.to_ascii_lowercase();
            let mut score = 10i32;
            if let Some(ref base) = cwd_base
                && wt.contains(base)
            {
                score += 40;
            }
            if !title_low.is_empty() && wt.contains(&title_low) {
                score += 30;
            }
            score
        });

    if let Some(win) = best {
        if win.minimized {
            drop(win.set_minimized(false));
        }
        drop(win.activate());
    }
}

/// Walks up to 8 parent PIDs via `/proc/<pid>/stat` and returns lowercased comm names.
pub fn read_ancestor_comms(mut pid: u32) -> Vec<String> {
    let mut comms = Vec::new();
    for _ in 0..8 {
        if pid <= 1 {
            break;
        }
        if let Ok(comm) = fs::read_to_string(format!("/proc/{pid}/comm")) {
            let c = comm.trim().to_ascii_lowercase();
            if !c.is_empty() {
                comms.push(c);
            }
        }
        let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
            break;
        };
        let Some(rparen) = stat.rfind(')') else {
            break;
        };
        let Some(ppid_str) = stat[rparen + 1..].split_whitespace().nth(1) else {
            break;
        };
        let Ok(ppid) = ppid_str.parse::<u32>() else {
            break;
        };
        if ppid == pid {
            break;
        }
        pid = ppid;
    }
    comms
}

// ---------------------------------------------------------------------------
// Collectors
// ---------------------------------------------------------------------------

fn modified_recently(path: &Path, max_age: Duration) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    let Ok(mtime) = meta.modified() else {
        return false;
    };
    SystemTime::now()
        .duration_since(mtime)
        .is_ok_and(|age| age <= max_age)
}

fn spawn_inotify_dir_watcher(
    roots: Vec<PathBuf>,
    thread_name: &'static str,
    mut on_wake: impl FnMut() + Send + 'static,
) {
    let _ = thread::Builder::new()
        .name(thread_name.into())
        .spawn(move || {
            let ifd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
            if ifd < 0 {
                return;
            }
            let mask = libc::IN_MODIFY
                | libc::IN_CREATE
                | libc::IN_MOVED_TO
                | libc::IN_CLOSE_WRITE
                | libc::IN_ATTRIB;
            let mut watched = HashSet::<PathBuf>::new();
            let mut add_watch = |p: &Path| {
                if !p.exists() || watched.contains(p) {
                    return;
                }
                if let Ok(c) = CString::new(p.as_os_str().as_bytes()) {
                    let wd = unsafe { libc::inotify_add_watch(ifd, c.as_ptr(), mask) };
                    if wd >= 0 {
                        watched.insert(p.to_path_buf());
                    }
                }
            };

            let refresh_watches = |add: &mut dyn FnMut(&Path)| {
                for r in &roots {
                    add(r);
                    if let Ok(rd) = fs::read_dir(r) {
                        for entry in rd.flatten() {
                            let p = entry.path();
                            if p.is_dir() {
                                add(&p);
                                let logs = p.join(".system_generated/logs");
                                if logs.is_dir() {
                                    add(&logs);
                                }
                                // Codex date hierarchy YYYY/MM/DD
                                if let Ok(rd2) = fs::read_dir(&p) {
                                    for e2 in rd2.flatten() {
                                        let p2 = e2.path();
                                        if p2.is_dir() {
                                            add(&p2);
                                            if let Ok(rd3) = fs::read_dir(&p2) {
                                                for e3 in rd3.flatten() {
                                                    let p3 = e3.path();
                                                    if p3.is_dir() {
                                                        add(&p3);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            };

            refresh_watches(&mut add_watch);
            on_wake();

            let mut buf = [0u8; 4096];
            let mut pfd = libc::pollfd {
                fd: ifd,
                events: libc::POLLIN,
                revents: 0,
            };
            loop {
                let rc = unsafe { libc::poll(&mut pfd, 1, -1) };
                if rc <= 0 {
                    continue;
                }
                while unsafe { libc::read(ifd, buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
                refresh_watches(&mut add_watch);
                on_wake();
            }
        });
}

fn spawn_antigravity_watcher(on_events: impl Fn(Vec<ParsedEvent>) + Send + 'static) {
    let Some(home) = home_dir() else {
        return;
    };
    let brain_root = home.join(".gemini/antigravity/brain");
    let mut offsets: HashMap<PathBuf, u64> = HashMap::new();
    let mut first_scan = true;
    spawn_inotify_dir_watcher(vec![brain_root.clone()], "shoji-ai-agy", move || {
        let Ok(rd) = fs::read_dir(&brain_root) else {
            return;
        };
        let mut events = Vec::new();
        for entry in rd.flatten() {
            let conv_id = entry.file_name().to_string_lossy().into_owned();
            let log_path = entry.path().join(".system_generated/logs/transcript.jsonl");
            if !log_path.is_file() {
                continue;
            }
            if first_scan && !modified_recently(&log_path, STARTUP_RECENCY) {
                if let Ok(m) = fs::metadata(&log_path) {
                    offsets.insert(log_path, m.len());
                }
                continue;
            }
            let Ok(mut f) = File::open(&log_path) else {
                continue;
            };
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            let prev = offsets.get(&log_path).copied().unwrap_or(0);
            if len < prev {
                offsets.insert(log_path.clone(), 0);
            }
            let start = offsets.get(&log_path).copied().unwrap_or(0);
            if len == start {
                continue;
            }
            if f.seek(SeekFrom::Start(start)).is_err() {
                continue;
            }
            let mut chunk = String::new();
            if f.read_to_string(&mut chunk).is_err() {
                continue;
            }
            // Only advance past complete lines.
            if let Some(last_nl) = chunk.rfind('\n') {
                let complete = &chunk[..last_nl];
                offsets.insert(log_path.clone(), start + last_nl as u64 + 1);
                for line in complete.lines() {
                    if let Some(ev) = parse_antigravity_line(&conv_id, line) {
                        events.push(ev);
                    }
                }
            }
        }
        first_scan = false;
        if !events.is_empty() {
            on_events(events);
        }
    });
}

fn parse_antigravity_line(conv_id: &str, line: &str) -> Option<ParsedEvent> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let ty = val.get("type").and_then(Value::as_str).unwrap_or("");
    let mut ev = ParsedEvent::new(AiProvider::Antigravity, conv_id.to_owned());

    match ty {
        "USER_INPUT" => {
            if val.get("source").and_then(Value::as_str) != Some("USER_EXPLICIT") {
                return None;
            }
            let content = val
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if content.starts_with("<CONTEXT_SUMMARY>") || content.starts_with("<SYSTEM_MESSAGE>") {
                return None;
            }
            let stripped = content
                .strip_prefix("<USER_REQUEST>")
                .map(|rest| rest.split("</USER_REQUEST>").next().unwrap_or(rest))
                .unwrap_or(content)
                .trim();
            ev.state = Some(AiTaskState::Working);
            if !stripped.is_empty() {
                ev.title = Some(truncate_line(stripped, 44));
            }
            ev.focus = Some("Reading request…".into());
            Some(ev)
        }
        "PLANNER_RESPONSE" => {
            let calls = val
                .get("tool_calls")
                .or_else(|| val.get("toolCalls"))
                .and_then(Value::as_array);
            if let Some(calls) = calls
                && !calls.is_empty()
            {
                let mut touched = false;
                for call in calls {
                    let name = call.get("name").and_then(Value::as_str).unwrap_or("");
                    let args = call.get("args").or_else(|| call.get("arguments"));
                    match name {
                        "update_focus" => {
                            let f_val = args.and_then(|a| a.get("focus")).map(decode_arg);
                            if let Some(f) = f_val.as_ref().and_then(Value::as_str) {
                                ev.focus = Some(truncate_line(f, 72));
                                ev.state = Some(AiTaskState::Working);
                                touched = true;
                            }
                        }
                        "update_steps" => {
                            let s_val = args.and_then(|a| a.get("steps")).map(decode_arg);
                            if let Some(arr) = s_val.as_ref().and_then(Value::as_array) {
                                ev.steps = Some(parse_todo_steps(arr));
                                ev.state = Some(AiTaskState::Working);
                                touched = true;
                            }
                        }
                        "ask_question" => {
                            let q_val = args.and_then(|a| a.get("questions")).map(decode_arg);
                            let q = q_val
                                .as_ref()
                                .and_then(Value::as_array)
                                .and_then(|arr| arr.first())
                                .and_then(|q| q.get("question"))
                                .and_then(Value::as_str)
                                .unwrap_or("Waiting for your answer");
                            ev.state = Some(AiTaskState::NeedsInput {
                                kind: InputNeedKind::Question,
                                prompt: truncate_line(q, 160),
                            });
                            ev.focus = Some("Question waiting".into());
                            touched = true;
                        }
                        "write_file" | "edit_file" => {
                            let meta_val =
                                args.and_then(|a| a.get("ArtifactMetadata")).map(decode_arg);
                            let req_fb = meta_val
                                .as_ref()
                                .and_then(|m| m.get("RequestFeedback"))
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            if req_fb {
                                let summary = meta_val
                                    .as_ref()
                                    .and_then(|m| m.get("Summary"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("Review the proposed plan to proceed");
                                ev.state = Some(AiTaskState::NeedsInput {
                                    kind: InputNeedKind::PlanReview,
                                    prompt: truncate_line(summary, 160),
                                });
                                ev.focus = Some("Plan review".into());
                            } else if !touched {
                                ev.state = Some(AiTaskState::Working);
                                ev.focus = Some(describe_tool_call(name, args));
                            }
                            touched = true;
                        }
                        other if !other.is_empty() => {
                            if !touched {
                                ev.state = Some(AiTaskState::Working);
                                ev.focus = Some(describe_tool_call(other, args));
                                touched = true;
                            }
                        }
                        _ => {}
                    }
                }
                touched.then_some(ev)
            } else {
                // Plain planner reply with no tool calls => turn finished.
                ev.state = Some(AiTaskState::Done);
                ev.focus = Some("Ready".into());
                Some(ev)
            }
        }
        "GENERIC" => {
            ev.state = Some(AiTaskState::Working);
            Some(ev)
        }
        _ => None,
    }
}

fn spawn_codex_watcher(on_events: impl Fn(Vec<ParsedEvent>) + Send + 'static) {
    let Some(home) = home_dir() else {
        return;
    };
    let sessions_root = home.join(".codex/sessions");
    let mut offsets: HashMap<PathBuf, u64> = HashMap::new();
    let mut first_scan = true;
    spawn_inotify_dir_watcher(vec![sessions_root.clone()], "shoji-ai-codex", move || {
        let mut files = Vec::new();
        collect_rollout_files(&sessions_root, &mut files);
        let mut events = Vec::new();
        for path in files {
            if first_scan && !modified_recently(&path, STARTUP_RECENCY) {
                if let Ok(m) = fs::metadata(&path) {
                    offsets.insert(path, m.len());
                }
                continue;
            }
            let Ok(mut f) = File::open(&path) else {
                continue;
            };
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            let start = offsets.get(&path).copied().unwrap_or(0);
            let start = if len < start { 0 } else { start };
            if len == start {
                continue;
            }
            if f.seek(SeekFrom::Start(start)).is_err() {
                continue;
            }
            let mut chunk = String::new();
            if f.read_to_string(&mut chunk).is_err() {
                continue;
            }
            if let Some(last_nl) = chunk.rfind('\n') {
                offsets.insert(path.clone(), start + last_nl as u64 + 1);
                let session_id = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "codex".into());
                for line in chunk[..last_nl].lines() {
                    if let Some(ev) = parse_codex_line(&session_id, line) {
                        events.push(ev);
                    }
                }
            }
        }
        first_scan = false;
        if !events.is_empty() {
            on_events(events);
        }
    });
}

fn collect_rollout_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_rollout_files(&p, out);
        } else if p
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("rollout-") && n.ends_with(".jsonl"))
        {
            out.push(p);
        }
    }
}

fn parse_codex_line(session_id: &str, line: &str) -> Option<ParsedEvent> {
    let val: Value = serde_json::from_str(line.trim()).ok()?;
    let payload = val.get("payload").unwrap_or(&val);
    let ty = payload
        .get("type")
        .or_else(|| val.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut ev = ParsedEvent::new(AiProvider::Codex, session_id.to_owned());

    match ty {
        "session_meta" => {
            ev.cwd = payload
                .get("cwd")
                .and_then(Value::as_str)
                .map(str::to_owned);
            ev.title = ev.cwd.as_deref().and_then(|p| {
                Path::new(p)
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
            });
            ev.state = Some(AiTaskState::Working);
            Some(ev)
        }
        "task_started" => {
            ev.state = Some(AiTaskState::Working);
            ev.focus = Some("Thinking…".into());
            Some(ev)
        }
        "function_call" | "custom_tool_call" => {
            let name = payload.get("name").and_then(Value::as_str).unwrap_or("");
            let args_val = payload
                .get("arguments")
                .and_then(Value::as_str)
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                .or_else(|| payload.get("arguments").cloned());
            if name == "update_plan"
                && let Some(plan) = args_val
                    .as_ref()
                    .and_then(|a| a.get("plan"))
                    .and_then(Value::as_array)
            {
                ev.steps = Some(parse_todo_steps(plan));
                ev.state = Some(AiTaskState::Working);
                ev.focus = Some("Updating plan…".into());
                return Some(ev);
            }
            if name == "request_user_input" {
                let q = args_val
                    .as_ref()
                    .and_then(|a| a.get("questions"))
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                    .and_then(|q| q.get("question"))
                    .and_then(Value::as_str)
                    .unwrap_or("Waiting for your answer");
                ev.state = Some(AiTaskState::NeedsInput {
                    kind: InputNeedKind::Question,
                    prompt: truncate_line(q, 160),
                });
                ev.focus = Some("Question waiting".into());
                return Some(ev);
            }
            if !name.is_empty() {
                ev.state = Some(AiTaskState::Working);
                ev.focus = Some(describe_tool_call(name, args_val.as_ref()));
                return Some(ev);
            }
            None
        }
        "task_complete" => {
            ev.state = Some(AiTaskState::Done);
            ev.focus = Some("Turn complete".into());
            Some(ev)
        }
        "agent_message" => {
            ev.state = Some(AiTaskState::Working);
            if let Some(msg) = payload.get("message").and_then(Value::as_str) {
                ev.focus = Some(truncate_line(msg, 72));
            }
            Some(ev)
        }
        _ => None,
    }
}

fn spawn_claude_todos_watcher(on_event: impl Fn(ParsedEvent) + Send + 'static) {
    let Some(home) = home_dir() else {
        return;
    };
    let dir = home.join(".claude/todos");
    let mut first = true;
    spawn_inotify_dir_watcher(vec![dir.clone()], "shoji-ai-cc-todos", move || {
        if first {
            first = false;
            return;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            return;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()) != Some("json")
                || !modified_recently(&p, Duration::from_secs(10))
            {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&p) else {
                continue;
            };
            let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            let session_id = p
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.split("-agent-").next())
                .unwrap_or("default")
                .to_owned();
            let mut ev = ParsedEvent::new(AiProvider::ClaudeCode, session_id);
            ev.steps = Some(parse_todo_steps(&arr));
            ev.state = Some(AiTaskState::Working);
            on_event(ev);
        }
    });
}

fn spawn_claude_desktop_log_watcher(on_event: impl Fn(ParsedEvent) + Send + 'static) {
    let Some(home) = home_dir() else {
        return;
    };
    let dir = home.join(".config/Claude/logs");
    let mut offsets: HashMap<PathBuf, u64> = HashMap::new();
    let mut first = true;
    spawn_inotify_dir_watcher(vec![dir.clone()], "shoji-ai-cd-logs", move || {
        let Ok(rd) = fs::read_dir(&dir) else {
            return;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let Ok(mut f) = File::open(&p) else {
                continue;
            };
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            if first {
                offsets.insert(p, len);
                continue;
            }
            let prev = offsets.get(&p).copied().unwrap_or(0);
            let start = if len < prev { 0 } else { prev };
            if len == start {
                continue;
            }
            if f.seek(SeekFrom::Start(start)).is_err() {
                continue;
            }
            let mut chunk = String::new();
            if f.read_to_string(&mut chunk).is_err() {
                continue;
            }
            offsets.insert(p.clone(), len);
            let low = chunk.to_ascii_lowercase();
            if low.contains("notification") && (low.contains("claude") || low.contains("ready")) {
                let mut ev =
                    ParsedEvent::new(AiProvider::ClaudeDesktop, format!("{NOTIFICATION_TASK}log"));
                ev.title = Some("Claude Desktop".into());
                ev.focus = Some("Response ready".into());
                ev.state = Some(AiTaskState::Done);
                on_event(ev);
            }
        }
        first = false;
    });
}

fn start_web_ai_poller() {
    let to_ui = ui_channel(move |tabs: Vec<crate::browser_bridge::AiWebTab>| {
        let now = Instant::now();
        let mut live_keys = HashSet::new();
        for tab in tabs {
            let provider = if tab.url.contains("chatgpt.com") || tab.url.contains("chat.openai.com")
            {
                AiProvider::ChatGptWeb
            } else if tab.url.contains("claude.ai") {
                AiProvider::ClaudeWeb
            } else {
                AiProvider::GeminiWeb
            };
            let t = tab.title.trim_start();
            let (state, clean_title) = if let Some(rest) = t.strip_prefix('❓') {
                (
                    AiTaskState::NeedsInput {
                        kind: InputNeedKind::Question,
                        prompt: "Waiting for your reply in Zen Browser".into(),
                    },
                    rest.trim(),
                )
            } else if let Some(rest) = t.strip_prefix('✅') {
                (AiTaskState::Done, rest.trim())
            } else if let Some(rest) = t.strip_prefix('⏳') {
                (AiTaskState::Working, rest.trim())
            } else if tab.audible {
                (AiTaskState::Working, t)
            } else {
                continue;
            };
            let tid = format!("tab-{}", tab.id);
            live_keys.insert(task_key(&provider, &tid));
            let mut ev = ParsedEvent::new(provider, tid);
            ev.title = Some(truncate_line(clean_title, 48));
            ev.focus = Some(match state {
                AiTaskState::Working => "Generating response…".into(),
                AiTaskState::Done => "Response ready".into(),
                AiTaskState::NeedsInput { .. } => "Needs input".into(),
            });
            ev.state = Some(state);
            ev.tab_url = Some(tab.url);
            apply_event(ev, now);
        }

        // Remove stale web tabs that disappeared from `list_ai_tabs`.
        let stale: Vec<String> = store().tasks.with_untracked(|list| {
            list.iter()
                .filter(|t| {
                    matches!(
                        t.provider,
                        AiProvider::ChatGptWeb | AiProvider::GeminiWeb | AiProvider::ClaudeWeb
                    ) && t.task_id.starts_with("tab-")
                        && !live_keys.contains(&task_key(&t.provider, &t.task_id))
                        && !matches!(t.state, AiTaskState::Done)
                })
                .map(|t| task_key(&t.provider, &t.task_id))
                .collect()
        });
        for k in stale {
            remove_by_key(&k);
        }
    });

    create_root(move || {
        let zen_open = memo(|| {
            settings().with(|s| s.live_activities.web_ai_enabled())
                && toplevels()
                    .all()
                    .iter()
                    .any(|t| t.app_id.to_ascii_lowercase().contains("zen"))
        });
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let running = Rc::new(RefCell::new(None::<Arc<AtomicBool>>));
        effect(move || {
            if zen_open.get() {
                if running.borrow().is_none() {
                    let stop = Arc::new(AtomicBool::new(false));
                    let stop_bg = stop.clone();
                    let tx = to_ui.clone();
                    let _ = thread::Builder::new()
                        .name("shoji-ai-web-poll".into())
                        .spawn(move || {
                            while !stop_bg.load(Ordering::Relaxed) {
                                tx.send(crate::browser_bridge::query_ai_tabs());
                                thread::sleep(WEB_POLL_INTERVAL);
                            }
                        });
                    *running.borrow_mut() = Some(stop);
                }
            } else if let Some(stop) = running.borrow_mut().take() {
                stop.store(true, Ordering::Relaxed);
            }
        });
    });
}

/// Seeds deterministic multi-task AI Live Activities for headless `preview --demo-activities`.
pub(crate) fn install_preview_demo() {
    let st = store();
    st.demo_mode.set(true);
    let now = Instant::now();
    st.tasks.set(vec![
        AiTask {
            provider: AiProvider::Antigravity,
            task_id: "agy-demo-1".into(),
            title: "shoji-bar-4 UX overhaul".into(),
            focus: "Rebuilding the island cards".into(),
            cwd: Some("/home/theowl77/.config/shoji-bar-4".into()),
            state: AiTaskState::Working,
            steps: vec![
                AiStep {
                    title: "Configure island glass shader".into(),
                    status: AiStepStatus::Done,
                },
                AiStep {
                    title: "Plot the download speed".into(),
                    status: AiStepStatus::Done,
                },
                AiStep {
                    title: "Purge built-in timers module".into(),
                    status: AiStepStatus::Done,
                },
                AiStep {
                    title: "Rebuild floating island cards".into(),
                    status: AiStepStatus::InProgress,
                },
                AiStep {
                    title: "Verify builds, previews & changelogs".into(),
                    status: AiStepStatus::Pending,
                },
            ],
            pid: None,
            tab_url: None,
            started_at: now.checked_sub(Duration::from_secs(210)).unwrap_or(now),
            updated_at: now,
            completed_at: None,
            rev: 1,
        },
        AiTask {
            provider: AiProvider::Antigravity,
            task_id: "agy-demo-2".into(),
            title: "shojiwm shader tuning".into(),
            focus: "Waiting for your answer".into(),
            cwd: Some("/home/theowl77/dotfiles".into()),
            state: AiTaskState::NeedsInput {
                kind: InputNeedKind::Question,
                prompt: "Should the overflow stack cap at 3 islands before scrolling?".into(),
            },
            steps: Vec::new(),
            pid: None,
            tab_url: None,
            started_at: now.checked_sub(Duration::from_secs(75)).unwrap_or(now),
            updated_at: now,
            completed_at: None,
            rev: 2,
        },
        AiTask {
            provider: AiProvider::ClaudeCode,
            task_id: "cc-demo-1".into(),
            title: "dotfiles".into(),
            focus: "Edit: linux-setup-logbook.md".into(),
            cwd: Some("/home/theowl77/dotfiles".into()),
            state: AiTaskState::Working,
            steps: vec![
                AiStep {
                    title: "Audit ShojiWM reform notes".into(),
                    status: AiStepStatus::Done,
                },
                AiStep {
                    title: "Update NOTES.md sections".into(),
                    status: AiStepStatus::Done,
                },
                AiStep {
                    title: "Add 22 Dec logbook entry".into(),
                    status: AiStepStatus::InProgress,
                },
                AiStep {
                    title: "Check markdown links".into(),
                    status: AiStepStatus::Pending,
                },
            ],
            pid: None,
            tab_url: None,
            started_at: now.checked_sub(Duration::from_secs(120)).unwrap_or(now),
            updated_at: now,
            completed_at: None,
            rev: 3,
        },
        // More steps than show at once.
        AiTask {
            provider: AiProvider::Codex,
            task_id: "codex-demo-1".into(),
            title: "liquid glass".into(),
            focus: "Edit: aura.wgsl".into(),
            cwd: None,
            state: AiTaskState::Working,
            steps: [
                ("Read the shader sources", AiStepStatus::Done),
                ("Find the square corners", AiStepStatus::Done),
                ("Cut the light by the glass", AiStepStatus::Done),
                ("Move the clouds with the beat", AiStepStatus::Done),
                ("Let the blobs merge and part", AiStepStatus::InProgress),
                ("Check the text stays readable", AiStepStatus::Pending),
                ("Measure the frames", AiStepStatus::Pending),
                ("Film the swap", AiStepStatus::Pending),
                ("Update the notes", AiStepStatus::Pending),
                ("Clean up", AiStepStatus::Pending),
            ]
            .map(|(title, status)| AiStep {
                title: title.into(),
                status,
            })
            .into(),
            pid: None,
            tab_url: None,
            started_at: now,
            updated_at: now,
            completed_at: None,
            rev: 4,
        },
        AiTask {
            provider: AiProvider::GeminiWeb,
            task_id: "gemini-demo-1".into(),
            title: "Trip to Kyoto".into(),
            focus: "Writing an answer".into(),
            cwd: None,
            state: AiTaskState::Working,
            steps: [
                ("Find flights in April", AiStepStatus::Done),
                ("Compare hotels in Gion", AiStepStatus::Done),
                ("Plan four days", AiStepStatus::Done),
                ("Write the summary", AiStepStatus::InProgress),
            ]
            .map(|(title, status)| AiStep {
                title: title.into(),
                status,
            })
            .into(),
            pid: None,
            tab_url: None,
            started_at: now,
            updated_at: now,
            completed_at: None,
            rev: 5,
        },
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_antigravity_transcript_events() {
        let focus = parse_antigravity_line(
            "conv-1",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"update_focus","args":{"focus":"Inspecting shaders"}}]}"#,
        )
        .unwrap();
        assert_eq!(focus.provider, AiProvider::Antigravity);
        assert_eq!(focus.focus.as_deref(), Some("Inspecting shaders"));
        assert_eq!(focus.state, Some(AiTaskState::Working));

        let steps = parse_antigravity_line(
            "conv-1",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"update_steps","args":{"steps":[{"title":"A","status":"done"},{"title":"B","status":"in_progress"}]}}]}"#,
        )
        .unwrap();
        assert_eq!(steps.steps.unwrap().len(), 2);

        let ask = parse_antigravity_line(
            "conv-1",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"ask_question","args":{"questions":[{"question":"Which color?"}]}}]}"#,
        )
        .unwrap();
        assert!(matches!(
            ask.state,
            Some(AiTaskState::NeedsInput { kind: InputNeedKind::Question, ref prompt }) if prompt == "Which color?"
        ));

        let done = parse_antigravity_line(
            "conv-1",
            r#"{"type":"PLANNER_RESPONSE","content":"All set."}"#,
        )
        .unwrap();
        assert_eq!(done.state, Some(AiTaskState::Done));
    }

    #[test]
    fn parses_claude_code_hooks_and_groups_distinct_providers() {
        let todo = serde_json::json!({
            "hook_event_name": "PreToolUse",
            "session_id": "s1",
            "cwd": "/tmp/my-app",
            "tool_name": "TodoWrite",
            "tool_input": {
                "todos": [
                    {"content": "Step 1", "status": "completed"},
                    {"content": "Step 2", "status": "in_progress"},
                    {"content": "Step 3", "status": "pending"}
                ]
            }
        });
        let ev_todo = parse_hook_value(&AiProvider::ClaudeCode, &todo).unwrap();
        assert_eq!(ev_todo.steps.as_ref().unwrap().len(), 3);
        assert_eq!(ev_todo.title.as_deref(), Some("my-app"));

        let ask = serde_json::json!({
            "hook_event_name": "PreToolUse",
            "session_id": "s1",
            "tool_name": "AskUserQuestion",
            "tool_input": {"questions": [{"question": "Deploy now?"}]}
        });
        let ev_ask = parse_hook_value(&AiProvider::ClaudeCode, &ask).unwrap();
        assert!(matches!(
            ev_ask.state,
            Some(AiTaskState::NeedsInput {
                kind: InputNeedKind::Question,
                ..
            })
        ));

        let perm = serde_json::json!({
            "hook_event_name": "Notification",
            "session_id": "s1",
            "notification_type": "permission_prompt",
            "message": "Claude needs permission to run bash"
        });
        let ev_perm = parse_hook_value(&AiProvider::ClaudeCode, &perm).unwrap();
        assert!(matches!(
            ev_perm.state,
            Some(AiTaskState::NeedsInput {
                kind: InputNeedKind::Approval,
                ..
            })
        ));

        let stop = serde_json::json!({
            "hook_event_name": "Stop",
            "session_id": "s1"
        });
        assert_eq!(
            parse_hook_value(&AiProvider::ClaudeCode, &stop)
                .unwrap()
                .state,
            Some(AiTaskState::Done)
        );

        // Claude Code and Claude Desktop stay separate pills; 2 Claude Code tasks merge into 1 pill.
        let ((), owner) = create_root(|| {
            store().demo_mode.set(true);
            clear_all();
            let now = Instant::now();
            apply_event(ev_todo, now);
            let mut cc2 = ParsedEvent::new(AiProvider::ClaudeCode, "s2");
            cc2.title = Some("second-repo".into());
            cc2.state = Some(AiTaskState::Working);
            apply_event(cc2, now);
            let mut cd = ParsedEvent::new(AiProvider::ClaudeDesktop, "d1");
            cd.title = Some("Desktop chat".into());
            cd.state = Some(AiTaskState::Working);
            apply_event(cd, now);

            let pills = provider_pills();
            assert_eq!(pills.len(), 2);
            let cc_pill = pills
                .iter()
                .find(|p| p.slug == "claude-code")
                .unwrap();
            assert_eq!(cc_pill.steps.as_deref(), Some("1/3"));
            let cards = |slug: &str| {
                let all = stacks();
                let of = all.iter().find(|(id, _)| id == slug).unwrap();
                of.1.iter().map(|e| e.id.clone()).collect::<Vec<_>>()
            };
            assert_eq!(cards("ai:claude-code"), ["s1", "s2"]);
            assert_eq!(cards("ai:claude-desktop"), ["d1"]);
            let other = pill_with("claude-code", "s2").unwrap();
            assert_eq!((other.front.as_str(), other.steps), ("s2", None));
            assert!(
                pills
                    .iter()
                    .any(|p| p.slug == "claude-desktop")
            );
            clear_all();
        });
        owner.dispose();
    }

    #[test]
    fn desktop_and_terminal_sessions_go_to_their_own_pills() {
        let none = Vec::new;
        assert_eq!(
            hook_provider("claude-code", Some("claude-desktop"), none),
            "claude-desktop"
        );
        assert_eq!(
            hook_provider("claude-code", Some("cli"), none),
            "claude-code"
        );
        assert_eq!(
            hook_provider("claude-code", None, || vec![
                "claude".into(),
                "claude-desktop".into()
            ]),
            "claude-desktop"
        );
        assert_eq!(
            hook_provider("claude-code", None, || vec!["fish".into()]),
            "claude-code"
        );
        assert_eq!(
            hook_provider("codex", Some("claude-desktop"), none),
            "codex"
        );
    }

    #[test]
    fn one_claude_session_never_makes_two_pills() {
        let ((), owner) = create_root(|| {
            store().demo_mode.set(true);
            clear_all();
            let now = Instant::now();
            let ask = |id: &str, provider| {
                let mut ev = ParsedEvent::new(provider, id);
                ev.state = Some(AiTaskState::Working);
                ev
            };
            apply_event(ask("notif-4", AiProvider::ClaudeDesktop), now);
            assert!(!has_desktop_session());
            // The to-do watcher may see the session before its hook does.
            apply_event(ask("s1", AiProvider::ClaudeCode), now);
            apply_event(ask("s1", AiProvider::ClaudeDesktop), now);
            apply_event(ask("s1", AiProvider::ClaudeCode), now);
            let pills = provider_pills();
            assert_eq!(pills.len(), 1);
            assert_eq!(pills[0].slug, "claude-desktop");
            assert_eq!(stacks()[0].1.len(), 1);
            assert!(has_desktop_session());

            clear_all();
            apply_event(ask("notif-4", AiProvider::ClaudeDesktop), now);
            notifications_gone(|id| id != 4);
            assert_eq!(active_task_count(), 0);
        });
        owner.dispose();
    }

    #[test]
    fn a_finished_helper_leaves_its_session_working() {
        let v = serde_json::json!({"hook_event_name": "SubagentStop", "session_id": "s1"});
        assert!(parse_hook_value(&AiProvider::ClaudeCode, &v).is_none());
    }

    #[test]
    fn follows_the_task_list_of_the_desktop_app() {
        let hook = |input: Value| {
            serde_json::json!({
                "hook_event_name": "PreToolUse",
                "session_id": "s1",
                "tool_name": "mcp__ccd_turn__update_plan",
                "tool_input": input,
            })
        };
        let list = hook(serde_json::json!({"items": [
            {"content": "A", "status": "in_progress"},
            {"content": "B", "status": "pending"},
            {"content": "C", "status": "pending"},
        ]}));
        let mut steps = parse_hook_value(&AiProvider::ClaudeDesktop, &list)
            .unwrap()
            .steps
            .unwrap();
        let next = hook(serde_json::json!({"advance": true}));
        let ev = parse_hook_value(&AiProvider::ClaudeDesktop, &next).unwrap();
        ev.step_move.unwrap().apply(&mut steps);
        assert_eq!(steps[0].status, AiStepStatus::Done);
        assert_eq!(steps[1].status, AiStepStatus::InProgress);
        let jump = hook(serde_json::json!({"done": [2], "start": 3}));
        let ev = parse_hook_value(&AiProvider::ClaudeDesktop, &jump).unwrap();
        ev.step_move.unwrap().apply(&mut steps);
        assert_eq!(steps[2].status, AiStepStatus::InProgress);
        assert_eq!(steps[1].status, AiStepStatus::Done);
    }

    #[test]
    fn parses_codex_rollout_events() {
        let plan = parse_codex_line(
            "rollout-1",
            r#"{"payload":{"type":"function_call","name":"update_plan","arguments":"{\"plan\":[{\"step\":\"Scan\",\"status\":\"completed\"},{\"step\":\"Fix\",\"status\":\"in_progress\"}]}"}}"#,
        )
        .unwrap();
        assert_eq!(plan.provider, AiProvider::Codex);
        assert_eq!(plan.steps.unwrap().len(), 2);

        let ask = parse_codex_line(
            "rollout-1",
            r#"{"payload":{"type":"function_call","name":"request_user_input","arguments":"{\"questions\":[{\"question\":\"Continue?\"}]}"}}"#,
        )
        .unwrap();
        assert!(matches!(
            ask.state,
            Some(AiTaskState::NeedsInput { kind: InputNeedKind::Question, ref prompt }) if prompt == "Continue?"
        ));

        let done =
            parse_codex_line("rollout-1", r#"{"payload":{"type":"task_complete"}}"#).unwrap();
        assert_eq!(done.state, Some(AiTaskState::Done));

        let started = parse_codex_line(
            "rollout-1",
            r#"{"type":"event_msg","payload":{"type":"task_started"}}"#,
        )
        .unwrap();
        assert_eq!(started.state, Some(AiTaskState::Working));
        assert_eq!(started.focus.as_deref(), Some("Thinking…"));

        let custom = parse_codex_line(
            "rollout-1",
            r#"{"type":"response_item","payload":{"type":"custom_tool_call","name":"exec"}}"#,
        )
        .unwrap();
        assert_eq!(custom.state, Some(AiTaskState::Working));
        assert_eq!(custom.focus.as_deref(), Some("Running exec"));
    }

    #[test]
    fn parses_real_stringified_antigravity_and_filters_system_inputs() {
        let focus = parse_antigravity_line(
            "conv-real",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"update_focus","args":{"focus":"\"Inspecting shaders\""}}]}"#,
        )
        .unwrap();
        assert_eq!(focus.focus.as_deref(), Some("Inspecting shaders"));

        let steps = parse_antigravity_line(
            "conv-real",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"update_steps","args":{"steps":"[{\"status\":\"done\",\"title\":\"Step 1\"},{\"status\":\"in_progress\",\"title\":\"Step 2\"}]"}}]}"#,
        )
        .unwrap();
        assert_eq!(steps.steps.unwrap().len(), 2);

        let ask = parse_antigravity_line(
            "conv-real",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"ask_question","args":{"questions":"[{\"question\":\"Proceed with build?\"}]"}}]}"#,
        )
        .unwrap();
        assert!(matches!(
            ask.state,
            Some(AiTaskState::NeedsInput { kind: InputNeedKind::Question, ref prompt }) if prompt == "Proceed with build?"
        ));

        let plan_review = parse_antigravity_line(
            "conv-real",
            r#"{"type":"PLANNER_RESPONSE","tool_calls":[{"name":"write_file","args":{"ArtifactMetadata":"{\"RequestFeedback\":true,\"Summary\":\"Review overhaul plan\"}"}}]}"#,
        )
        .unwrap();
        assert!(matches!(
            plan_review.state,
            Some(AiTaskState::NeedsInput { kind: InputNeedKind::PlanReview, ref prompt }) if prompt == "Review overhaul plan"
        ));

        let user = parse_antigravity_line(
            "conv-real",
            r#"{"source":"USER_EXPLICIT","type":"USER_INPUT","content":"<USER_REQUEST>\nFix top bar pills\n</USER_REQUEST>"}"#,
        )
        .unwrap();
        assert_eq!(user.title.as_deref(), Some("Fix top bar pills"));

        assert!(
            parse_antigravity_line(
                "conv-real",
                r#"{"source":"USER_EXPLICIT","type":"USER_INPUT","content":"<CONTEXT_SUMMARY>..."}"#,
            )
            .is_none()
        );
        assert!(
            parse_antigravity_line(
                "conv-real",
                r#"{"source":"SYSTEM","type":"USER_INPUT","content":"internal"}"#,
            )
            .is_none()
        );
    }
}
