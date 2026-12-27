//! What the user chose, kept in `$XDG_STATE_HOME/shoji-bar-4/settings.json` and written back
//! whenever it changes.

use anti_webui::prelude::*;
use serde_json::{Value, json};
use std::cell::Cell;
use std::path::PathBuf;
use std::time::Duration;

/// When light mode starts and ends in [`ThemeMode::Auto`], in minutes after midnight.
pub const LIGHT_START_DEFAULT: u16 = 7 * 60;
pub const LIGHT_END_DEFAULT: u16 = 19 * 60;

/// `"HH:MM"` for minutes after midnight.
pub fn hhmm(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}

/// Minutes after midnight from `"HH:MM"`.
fn from_hhmm(s: &str) -> Option<u16> {
    let (h, m) = s.split_once(':')?;
    let (h, m): (u16, u16) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Light, dark, or following the time of day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
    /// Light from [`Settings::light_start`] to [`Settings::light_end`].
    Auto,
}

impl ThemeMode {
    fn name(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Auto => "auto",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "light" => Self::Light,
            "dark" => Self::Dark,
            "auto" => Self::Auto,
            _ => return None,
        })
    }
}

/// How the other colors of the picker follow the first one round the hue wheel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Harmony {
    Complementary,
    Analogous,
    Split,
    Triadic,
}

impl Harmony {
    pub const ALL: [Harmony; 4] = [
        Self::Complementary,
        Self::Analogous,
        Self::Split,
        Self::Triadic,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Complementary => "complementary",
            Self::Analogous => "analogous",
            Self::Split => "split",
            Self::Triadic => "triadic",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|h| h.name() == name)
    }

    /// The harmonies that make sense for `count` colors: complementary needs exactly two.
    pub fn available(count: u8) -> &'static [Harmony] {
        match count {
            0 | 1 => &[],
            2 => &Self::ALL,
            _ => &[Self::Split, Self::Analogous, Self::Triadic],
        }
    }

    /// The next harmony for `count` colors, round again after the last.
    pub fn next(self, count: u8) -> Self {
        let list = Self::available(count);
        match list.iter().position(|h| *h == self) {
            Some(i) => list[(i + 1) % list.len()],
            None => list.first().copied().unwrap_or(self),
        }
    }

    /// The same harmony if `count` colors allow it, else the first one that does.
    pub fn fit(self, count: u8) -> Self {
        let list = Self::available(count);
        if list.is_empty() || list.contains(&self) {
            self
        } else {
            list[0]
        }
    }

    /// Degrees added to the first color's hue for the second and third colors.
    pub fn offsets(self, count: u8) -> &'static [f32] {
        match (count, self) {
            (0 | 1, _) => &[],
            (2, Self::Complementary) => &[180.0],
            (2, Self::Analogous) => &[310.0],
            (2, Self::Split) => &[150.0],
            (2, Self::Triadic) => &[120.0],
            (_, Self::Analogous) => &[50.0, 310.0],
            (_, Self::Triadic) => &[120.0, 240.0],
            (_, _) => &[150.0, 210.0],
        }
    }
}

/// The glass: how much of the color goes into it, and how solid it is.
pub const ACCENT_DEFAULT: f32 = 0.5;
/// Tint: how light or dark the ice is, from clear slate glass (0) through the look of before
/// ([`TINT_DEFAULT`]) to near-black ice in dark mode and near-white ice in light mode (1). It
/// changes the color of the glass, never how see-through it is: more opaque surfaces would leave
/// the crystal shaders' band and turn into plain blur.
pub const TINT_DEFAULT: f32 = 0.4;

/// The fixed brightness the picker's colors are made at: only hue and saturation are chosen.
pub const SEED_VALUE: f32 = 0.72;

/// `0xRRGGBB` from hue (degrees), saturation and value (0..1).
pub fn hsv_hex(hue: f32, sat: f32, value: f32) -> u32 {
    let h = hue.rem_euclid(360.0) / 60.0;
    let c = value * sat;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = value - c;
    let byte = |v: f32| (((v + m).clamp(0.0, 1.0)) * 255.0).round() as u32;
    (byte(r) << 16) | (byte(g) << 8) | byte(b)
}

/// Hue (degrees) and saturation of `0xRRGGBB`.
pub fn hex_hue_sat(hex: u32) -> (f32, f32) {
    let r = ((hex >> 16) & 0xff) as f32 / 255.0;
    let g = ((hex >> 8) & 0xff) as f32 / 255.0;
    let b = (hex & 0xff) as f32 / 255.0;
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let sat = if max > 0.0 { d / max } else { 0.0 };
    let hue = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (hue, sat)
}

/// Where the bar sits on each output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarPosition {
    Top,
    Left,
    Right,
}

impl BarPosition {
    pub const ALL: [BarPosition; 3] = [Self::Top, Self::Left, Self::Right];

    pub fn is_vertical(self) -> bool {
        self != Self::Top
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }
}

/// Which Live Activity producers are enabled in the top bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveActivitiesConfig {
    pub media: bool,
    pub privacy: bool,
    pub ipc: bool,
    /// Master switch for the unified "Downloads & transfers" pill.
    pub progress: bool,
    pub progress_zen: bool,
    pub progress_kio: bool,
    pub progress_steam: bool,
    pub progress_pacman: bool,
    pub progress_dbus: bool,
    /// Master switch for per-AI Live Activity pills.
    pub ai: bool,
    pub ai_antigravity: bool,
    pub ai_claude_code: bool,
    pub ai_claude_desktop: bool,
    pub ai_codex: bool,
    pub ai_web: bool,
    /// Builds with cargo.
    pub cargo: bool,
    /// The stopwatch of the clock app while it runs.
    pub stopwatch: bool,
    pub gpu: bool,
}

impl LiveActivitiesConfig {
    pub fn zen_enabled(self) -> bool {
        self.progress && self.progress_zen
    }

    pub fn kio_enabled(self) -> bool {
        self.progress && self.progress_kio
    }

    pub fn steam_enabled(self) -> bool {
        self.progress && self.progress_steam
    }

    pub fn pacman_enabled(self) -> bool {
        self.progress && self.progress_pacman
    }

    pub fn dbus_enabled(self) -> bool {
        self.progress && self.progress_dbus
    }

    pub fn antigravity_enabled(self) -> bool {
        self.ai && self.ai_antigravity
    }

    pub fn claude_code_enabled(self) -> bool {
        self.ai && self.ai_claude_code
    }

    pub fn claude_desktop_enabled(self) -> bool {
        self.ai && self.ai_claude_desktop
    }

    pub fn codex_enabled(self) -> bool {
        self.ai && self.ai_codex
    }

    pub fn web_ai_enabled(self) -> bool {
        self.ai && self.ai_web
    }
}

impl Default for LiveActivitiesConfig {
    fn default() -> Self {
        Self {
            media: true,
            privacy: true,
            ipc: true,
            progress: true,
            progress_zen: true,
            progress_kio: true,
            progress_steam: true,
            progress_pacman: true,
            progress_dbus: true,
            ai: true,
            ai_antigravity: true,
            ai_claude_code: true,
            ai_claude_desktop: true,
            ai_codex: true,
            ai_web: true,
            cargo: true,
            stopwatch: true,
            gpu: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub mode: ThemeMode,
    /// The first color of the picker: its hue in degrees and its saturation (0..1).
    pub hue: f32,
    pub sat: f32,
    /// How many colors the picker has, 1 to 3: the scheme's primary, secondary and tertiary.
    pub color_count: u8,
    /// How the second and third colors follow the first.
    pub harmony: Harmony,
    /// How much of the color goes into the glass (0..1).
    pub accent: f32,
    /// How light or dark the ice is (0..1), see [`TINT_DEFAULT`].
    pub tint: f32,
    pub wallpaper: Option<PathBuf>,
    /// The desktop entry ids of the apps the dock always shows, in order.
    pub pinned: Vec<String>,
    pub bar_position: BarPosition,
    pub clock_24h: bool,
    pub clock_seconds: bool,
    /// Whether scroll bars are drawn, in the shell and in GTK and Qt apps; what they are on still
    /// scrolls with the wheel and touch when they aren't.
    pub show_scrollbars: bool,
    /// When light mode starts and ends in [`ThemeMode::Auto`], in minutes after midnight. The end
    /// may come before the start, for light through the night.
    pub light_start: u16,
    pub light_end: u16,
    /// The user's picture, a copy kept next to this file; `None` for the desktop's.
    pub avatar: Option<PathBuf>,
    /// Per-producer toggles for top-bar Live Activities.
    pub live_activities: LiveActivitiesConfig,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Dark,
            hue: 265.0,
            sat: 0.6,
            color_count: 1,
            harmony: Harmony::Complementary,
            accent: ACCENT_DEFAULT,
            tint: TINT_DEFAULT,
            wallpaper: None,
            pinned: [
                "org.kde.dolphin",
                "google-chrome",
                "kitty",
                "com.microsoft.VSCode",
                "discord",
                "org.kde.kate",
            ]
            .map(String::from)
            .to_vec(),
            bar_position: BarPosition::Top,
            clock_24h: true,
            clock_seconds: false,
            show_scrollbars: true,
            light_start: LIGHT_START_DEFAULT,
            light_end: LIGHT_END_DEFAULT,
            avatar: None,
            live_activities: LiveActivitiesConfig::default(),
        }
    }
}

impl Settings {
    /// Whether it is light at `minutes` after midnight in [`ThemeMode::Auto`].
    pub fn light_at(&self, minutes: u16) -> bool {
        let (a, b) = (self.light_start, self.light_end);
        if a <= b {
            (a..b).contains(&minutes)
        } else {
            minutes >= a || minutes < b
        }
    }

    /// The first color's hue, as `0xRRGGBB` at full saturation.
    pub fn seed(&self) -> u32 {
        hsv_hex(self.hue, 1.0, SEED_VALUE)
    }

    /// Every color of the picker, the first one first, as `0xRRGGBB`: their hues only, at full
    /// saturation. How colorful the scheme is comes from [`Settings::sat`] (see
    /// `theme::scheme_for`), since Material's schemes set their own chroma whatever the seed's.
    pub fn seeds(&self) -> Vec<u32> {
        let mut seeds = vec![self.seed()];
        for offset in self.harmony.offsets(self.color_count) {
            seeds.push(hsv_hex(self.hue + offset, 1.0, SEED_VALUE));
        }
        seeds
    }

    fn to_json(&self) -> Value {
        json!({
            "mode": self.mode.name(),
            "seed": format!("#{:06x}", self.seed()),
            "hue": self.hue,
            "sat": self.sat,
            "color_count": self.color_count,
            "harmony": self.harmony.name(),
            "accent": self.accent,
            "tint": self.tint,
            "wallpaper": self.wallpaper.as_ref().map(|p| p.to_string_lossy().into_owned()),
            "pinned": self.pinned,
            "bar_position": self.bar_position.name(),
            "clock_24h": self.clock_24h,
            "clock_seconds": self.clock_seconds,
            "show_scrollbars": self.show_scrollbars,
            "light_start": hhmm(self.light_start),
            "light_end": hhmm(self.light_end),
            "avatar": self.avatar.as_ref().map(|p| p.to_string_lossy().into_owned()),
            "live_activities": {
                "media": self.live_activities.media,
                "privacy": self.live_activities.privacy,
                "ipc": self.live_activities.ipc,
                "progress": self.live_activities.progress,
                "progress_zen": self.live_activities.progress_zen,
                "progress_kio": self.live_activities.progress_kio,
                "progress_steam": self.live_activities.progress_steam,
                "progress_pacman": self.live_activities.progress_pacman,
                "progress_dbus": self.live_activities.progress_dbus,
                "ai": self.live_activities.ai,
                "ai_antigravity": self.live_activities.ai_antigravity,
                "ai_claude_code": self.live_activities.ai_claude_code,
                "ai_claude_desktop": self.live_activities.ai_claude_desktop,
                "ai_codex": self.live_activities.ai_codex,
                "ai_web": self.live_activities.ai_web,
                "cargo": self.live_activities.cargo,
                "stopwatch": self.live_activities.stopwatch,
                "gpu": self.live_activities.gpu,
            },
        })
    }

    /// What is in the file over the defaults: a key that is missing or wrong keeps its default.
    fn from_json(v: &Value) -> Self {
        let mut s = Self::default();
        let str_of = |k: &str| v.get(k).and_then(Value::as_str);
        let bool_of = |k: &str| v.get(k).and_then(Value::as_bool);
        if let Some(m) = str_of("mode").and_then(ThemeMode::from_name) {
            s.mode = m;
        }
        let f32_of = |k: &str| v.get(k).and_then(Value::as_f64).map(|x| x as f32);
        match (f32_of("hue"), f32_of("sat")) {
            (Some(h), Some(sat)) => {
                s.hue = h.rem_euclid(360.0);
                s.sat = sat.clamp(0.0, 1.0);
            }
            // A file from before the picker keeps its color.
            _ => {
                if let Some(seed) = str_of("seed")
                    .and_then(|h| u32::from_str_radix(h.trim_start_matches('#'), 16).ok())
                {
                    (s.hue, s.sat) = hex_hue_sat(seed & 0xffffff);
                }
            }
        }
        if let Some(n) = v.get("color_count").and_then(Value::as_u64) {
            s.color_count = n.clamp(1, 3) as u8;
        }
        if let Some(h) = str_of("harmony").and_then(Harmony::from_name) {
            s.harmony = h;
        }
        s.harmony = s.harmony.fit(s.color_count);
        if let Some(a) = f32_of("accent") {
            s.accent = a.clamp(0.0, 1.0);
        }
        if let Some(t) = f32_of("tint") {
            s.tint = t.clamp(0.0, 1.0);
        }
        s.wallpaper = str_of("wallpaper").map(PathBuf::from);
        s.avatar = str_of("avatar").map(PathBuf::from);
        if let Some(list) = v.get("pinned").and_then(Value::as_array) {
            s.pinned = list
                .iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect();
        }
        if let Some(p) = str_of("bar_position").and_then(BarPosition::from_name) {
            s.bar_position = p;
        }
        if let Some(b) = bool_of("clock_24h") {
            s.clock_24h = b;
        }
        if let Some(b) = bool_of("clock_seconds") {
            s.clock_seconds = b;
        }
        if let Some(b) = bool_of("show_scrollbars") {
            s.show_scrollbars = b;
        }
        if let Some(m) = str_of("light_start").and_then(from_hhmm) {
            s.light_start = m;
        }
        if let Some(m) = str_of("light_end").and_then(from_hhmm) {
            s.light_end = m;
        }
        if let Some(la) = v.get("live_activities").and_then(Value::as_object) {
            let la_bool = |k: &str| la.get(k).and_then(Value::as_bool);
            if let Some(b) = la_bool("media") {
                s.live_activities.media = b;
            }
            if let Some(b) = la_bool("privacy") {
                s.live_activities.privacy = b;
            }
            if let Some(b) = la_bool("ipc") {
                s.live_activities.ipc = b;
            }
            if let Some(b) = la_bool("progress") {
                s.live_activities.progress = b;
            }
            if let Some(b) = la_bool("progress_zen") {
                s.live_activities.progress_zen = b;
            }
            if let Some(b) = la_bool("progress_kio") {
                s.live_activities.progress_kio = b;
            }
            if let Some(b) = la_bool("progress_steam") {
                s.live_activities.progress_steam = b;
            }
            if let Some(b) = la_bool("progress_pacman") {
                s.live_activities.progress_pacman = b;
            }
            if let Some(b) = la_bool("progress_dbus") {
                s.live_activities.progress_dbus = b;
            }
            if let Some(b) = la_bool("ai") {
                s.live_activities.ai = b;
            }
            if let Some(b) = la_bool("ai_antigravity") {
                s.live_activities.ai_antigravity = b;
            }
            if let Some(b) = la_bool("ai_claude_code") {
                s.live_activities.ai_claude_code = b;
            }
            if let Some(b) = la_bool("ai_claude_desktop") {
                s.live_activities.ai_claude_desktop = b;
            }
            if let Some(b) = la_bool("ai_codex") {
                s.live_activities.ai_codex = b;
            }
            if let Some(b) = la_bool("ai_web") {
                s.live_activities.ai_web = b;
            }
            if let Some(b) = la_bool("cargo") {
                s.live_activities.cargo = b;
            }
            if let Some(b) = la_bool("stopwatch") {
                s.live_activities.stopwatch = b;
            }
            if let Some(b) = la_bool("gpu") {
                s.live_activities.gpu = b;
            }
        }
        s
    }
}

fn path() -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    state.join("shoji-bar-4").join("settings.json")
}

fn load() -> Settings {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|v| Settings::from_json(&v))
        .unwrap_or_default()
}

fn save(settings: &Settings) {
    let path = path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let text = serde_json::to_string_pretty(&settings.to_json()).unwrap_or_default();
    // Written next to it and moved over it, so that a crash never leaves half a file.
    let partial = path.with_extension("json.partial");
    if std::fs::write(&partial, text).is_ok() {
        let _ = std::fs::rename(&partial, &path);
    }
}

thread_local! {
    static SETTINGS: Cell<Option<Signal<Settings>>> = const { Cell::new(None) };
    static SAVING: Cell<bool> = const { Cell::new(true) };
}

/// Keeps changes from being written, for pictures of the shell.
pub fn never_save() {
    SAVING.with(|s| s.set(false));
}

/// The settings of the shell. Reading them tracks them; writing them saves them a moment later.
pub fn settings() -> Signal<Settings> {
    SETTINGS.with(|cell| {
        cell.get().unwrap_or_else(|| {
            let (s, _) = create_root(|| {
                let s = signal(load());
                // Saves once things have settled, not on every step of a slider.
                let pending: Cell<Option<Timeout>> = Cell::new(None);
                let first = Cell::new(true);
                effect(move || {
                    let now = s.get();
                    if first.replace(false) || !SAVING.with(Cell::get) {
                        return;
                    }
                    if let Some(t) = pending.take() {
                        t.cancel();
                    }
                    pending.set(Some(set_timeout(Duration::from_millis(400), move || {
                        save(&now)
                    })));
                });
                s
            });
            cell.set(Some(s));
            s
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_activities_progress_subtoggles_default_true_and_round_trip() {
        let old = json!({
            "live_activities": {
                "progress": false,
                "media": true
            }
        });
        let s = Settings::from_json(&old);
        assert!(!s.live_activities.progress);
        assert!(s.live_activities.progress_zen);
        assert!(s.live_activities.progress_kio);
        assert!(s.live_activities.progress_steam);
        assert!(s.live_activities.progress_pacman);
        assert!(s.live_activities.progress_dbus);
        assert!(!s.live_activities.zen_enabled());

        let mut custom = Settings::default();
        custom.live_activities.progress_steam = false;
        custom.live_activities.progress_pacman = false;
        custom.live_activities.ai_web = false;
        let parsed = Settings::from_json(&custom.to_json());
        assert!(parsed.live_activities.zen_enabled());
        assert!(parsed.live_activities.kio_enabled());
        assert!(!parsed.live_activities.steam_enabled());
        assert!(!parsed.live_activities.pacman_enabled());
        assert!(parsed.live_activities.dbus_enabled());
        assert!(parsed.live_activities.antigravity_enabled());
        assert!(parsed.live_activities.claude_code_enabled());
        assert!(parsed.live_activities.codex_enabled());
        assert!(!parsed.live_activities.web_ai_enabled());
    }
}
