//! The stopwatch of the clock app, as a pill while it runs.
//!
//! The app is `shojiwm-clock`. It keeps what its stopwatch knows in
//! `~/.local/state/shojiwm-clock/stopwatch.json`, by the time of day, so it counts on while its
//! window is closed. The bar only reads that file, and only when it changes.

use crate::inotify::{add_watch, parse_inotify_events};
use crate::live_activity_panel::{click, end_of, line, quiet, row, rows};
use crate::theme::{TextStyle, live_fg};
use crate::ui::*;
use anti_webui::prelude::*;
use serde_json::Value;
use std::cell::Cell;
use std::f32::consts::TAU;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The id of its activity.
pub const ID: &str = "stopwatch";
const APP: &str = "shojiwm-clock";
const FILE: &str = "stopwatch.json";
/// The drop of the app's dial.
const DROP: u32 = 0xdfd1ff;

/// What the app keeps. Times are in milliseconds, `since` from 1970 on.
#[derive(Clone, Debug, Default, PartialEq)]
struct Watch {
    /// When it was started last, or `None` while it stands still.
    since: Option<i64>,
    /// What it had counted until then.
    before: i64,
    laps: Vec<i64>,
}

impl Watch {
    fn read(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        Some(Self {
            since: v.get("since")?.as_i64(),
            before: v.get("before")?.as_i64()?.max(0),
            laps: v
                .get("laps")?
                .as_array()?
                .iter()
                .filter_map(Value::as_i64)
                .collect(),
        })
    }

    fn total(&self, now: i64) -> i64 {
        self.before + self.since.map_or(0, |s| (now - s).max(0))
    }

    /// The time of the lap that goes on.
    fn lap_time(&self, now: i64) -> i64 {
        (self.total(now) - self.laps.iter().sum::<i64>()).max(0)
    }
}

struct Store {
    watch: Signal<Watch>,
    /// The moment that is shown: it goes on once a second while the stopwatch runs.
    now: Signal<i64>,
}

thread_local! {
    static STORE: Cell<Option<&'static Store>> = const { Cell::new(None) };
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn store() -> &'static Store {
    STORE.with(|s| {
        if let Some(st) = s.get() {
            return st;
        }
        let (st, _) = create_root(|| {
            let st = &*Box::leak(Box::new(Store {
                watch: signal(Watch::default()),
                now: signal(now()),
            }));
            // Just after each full second of what it shows, and never while it stands still.
            effect(move || {
                let shown = st.now.get();
                if let Some(wait) = st.watch.with(|w| next_second(w, shown)) {
                    set_timeout(wait, move || st.now.set(now()));
                }
            });
            st
        });
        s.set(Some(st));
        st
    })
}

fn next_second(w: &Watch, now: i64) -> Option<Duration> {
    w.since?;
    Some(Duration::from_millis(
        (1000 - w.total(now).rem_euclid(1000)) as u64 + 4,
    ))
}

fn receive(w: Watch) {
    let st = store();
    batch(|| {
        st.now.set(now());
        st.watch.set_if_changed(w);
    });
}

fn folder() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .map(|d| d.join(APP))
}

fn load(folder: &Path) -> Watch {
    std::fs::read_to_string(folder.join(FILE))
        .ok()
        .and_then(|t| Watch::read(&t))
        .unwrap_or_default()
}

pub fn install() {
    let Some(folder) = folder() else {
        return;
    };
    let to = ui_channel(receive);
    let _ = std::thread::Builder::new()
        .name("stopwatch".into())
        .spawn(move || {
            // The app may be opened for the first time later, and then uses this folder.
            let _ = std::fs::create_dir_all(&folder);
            let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
            if fd < 0 {
                return;
            }
            // The app writes beside the file and moves that over it.
            let mask = libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE | libc::IN_DELETE;
            if add_watch(fd, &folder, mask) < 0 {
                unsafe { libc::close(fd) };
                return;
            }
            to.send(load(&folder));
            let mut buf = [0u8; 4096];
            loop {
                let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
                if n <= 0 {
                    if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    unsafe { libc::close(fd) };
                    return;
                }
                let events = parse_inotify_events(&buf[..n as usize]);
                if events.iter().any(|(_, name)| name == FILE) {
                    to.send(load(&folder));
                }
            }
        });
}

pub(crate) fn install_preview_demo() {
    receive(Watch {
        since: Some(now() - 15_360),
        before: 240_850,
        laps: vec![58_120, 61_940, 57_310, 63_480],
    });
}

// The pill.

pub struct Pill {
    pub session_key: String,
    pub peek_token: String,
    pub peek_text: String,
}

/// There is one only while the stopwatch runs.
pub fn pill() -> Option<Pill> {
    store().watch.with(|w| {
        let since = w.since?;
        Some(Pill {
            session_key: format!("stopwatch:{since}"),
            peek_token: format!("stopwatch:{since}:{}", w.laps.len()),
            peek_text: match w.laps.last() {
                Some(took) => format!("Lap {}  {}", w.laps.len(), hundredths(*took)),
                None => "Stopwatch".into(),
            },
        })
    })
}

/// "4:16", and from an hour on "1:04:16".
fn clock(ms: i64) -> String {
    let s = ms / 1000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// [`clock`] for a pill, which has no room for seconds after an hour: "1h04".
fn short_clock(ms: i64) -> String {
    match ms / 3_600_000 {
        0 => clock(ms),
        h @ 1..=9 => format!("{h}h{:02}", ms / 60_000 % 60),
        h => format!("{h}h"),
    }
}

fn hundredths(ms: i64) -> String {
    format!("{}.{:02}", clock(ms), ms / 10 % 100)
}

fn total() -> i64 {
    let st = store();
    let now = st.now.get();
    st.watch.with(|w| w.total(now))
}

/// The rim of the dial, with the drop that goes round it once a minute.
fn dial(size: f32) -> Div {
    let (thick, drop) = (size * 0.09, size * 0.28);
    let out = (size - thick) / 2.0;
    div()
        .flex_none()
        .size(size)
        .relative()
        .child(
            div()
                .absolute()
                .inset(0.0)
                .rounded(size / 2.0)
                .border(thick)
                .border_color(rgb(DROP).with_alpha(0.32)),
        )
        .child(
            div()
                .absolute()
                .size(drop)
                .rounded(drop / 2.0)
                .bg(rgb(DROP))
                .dyn_style(move |s| {
                    let (sin, cos) = (total() as f32 / 60_000.0 * TAU).sin_cos();
                    let corner = (size - drop) / 2.0;
                    s.left(corner + sin * out).top(corner - cos * out)
                }),
        )
}

pub fn compact(vertical: bool) -> Div {
    crate::live_activities::ends(
        vertical,
        dial(16.0),
        crate::live_activities::value(vertical, || short_clock(total())),
    )
}

pub fn accent() -> Color {
    rgb(DROP)
}

// The island.

/// The window of the app, or the app itself where it has none.
fn open_app() {
    if !crate::live_activity_panel::focus_app(APP) {
        let _ = Command::new(APP).spawn();
    }
    crate::panels::close();
}

pub fn body() -> Div {
    let st = store();
    let lap = memo(move || {
        let now = st.now.get();
        st.watch
            .with(|w| (!w.laps.is_empty()).then(|| (w.laps.len() + 1, w.lap_time(now))))
    });
    let hovered = signal(false);
    rows().child(row(
        hovered,
        click(open_app),
        line()
            .gap(12.0_f32)
            .child(dial(30.0))
            .child(
                div().flex_1().min_w(0.0).flex().flex_col().child(
                    txt(TextStyle::HEADLINE_SMALL, || clock(total()))
                        // Wide and solid, as on the dial of the app.
                        .font_weight(FontWeight::BOLD)
                        .font_axis(b"wdth", 116.0)
                        .dyn_style(|s| s.text_color(live_fg())),
                ),
            )
            .child(end_of(
                hovered,
                div().flex_none().child(quiet(move || match lap.get() {
                    Some((n, took)) => format!("Lap {n}  {}", clock(took)),
                    None => "Stopwatch".into(),
                })),
                Vec::new,
            )),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_app_keeps() {
        let w =
            Watch::read(r#"{"since":1798369013000,"before":500,"laps":[58120,61940]}"#).unwrap();
        assert_eq!(w.total(1_798_369_014_000), 1500);
        assert_eq!(w.laps, [58_120, 61_940]);
        let still = Watch::read(r#"{"since":null,"before":500,"laps":[]}"#).unwrap();
        assert_eq!((still.since, still.total(9)), (None, 500));
        for broken in ["", "{}", "[]", r#"{"since":1}"#] {
            assert_eq!(Watch::read(broken), None, "{broken}");
        }
    }

    #[test]
    fn times_fit_into_a_pill() {
        assert_eq!(short_clock(0), "0:00");
        assert_eq!(short_clock(256_210), "4:16");
        assert_eq!(short_clock(3_599_999), "59:59");
        assert_eq!(short_clock(3_856_000), "1h04");
        assert_eq!(short_clock(90_000_000), "25h");
        assert_eq!(clock(3_856_000), "1:04:16");
        assert_eq!(hundredths(63_480), "1:03.48");
    }

    #[test]
    fn waits_for_the_next_full_second_only_while_it_runs() {
        let mut w = Watch {
            since: Some(1000),
            before: 300,
            laps: Vec::new(),
        };
        assert_eq!(next_second(&w, 1000), Some(Duration::from_millis(704)));
        assert_eq!(next_second(&w, 1700), Some(Duration::from_millis(1004)));
        w.since = None;
        assert_eq!(next_second(&w, 1700), None);
    }
}
