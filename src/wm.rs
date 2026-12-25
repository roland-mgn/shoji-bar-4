//! Tells ShojiWM the color scheme, so that the window frames of a config that wants it
//! (`~/.config/shojiwm`) are drawn in the same colors as the shell.
//!
//! It goes over the config's IPC socket (`$XDG_RUNTIME_DIR/shojiwm-$WAYLAND_DISPLAY.sock`) as
//! `{"method":"theme.set","params":{...}}`, the roles named as in Material 3 (`primary`,
//! `surfaceContainerHigh`, ...) in `#rrggbb`. The scheme is sent again whenever it changes and
//! whenever the connection is made again: the socket is made anew when the config is reloaded.
//! A config that doesn't know `theme.set` leaves it unanswered.

use crate::settings::settings;
use crate::theme::{hex_of, is_dark, scheme_for};
use anti_webui::prelude::*;
use anti_webui_md3e::ColorScheme;
use std::cell::Cell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, Once};
use std::time::Duration;

fn socket() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
    dir.join(format!("shojiwm-{display}.sock"))
}

/// What there is to send, and which connections have gone away.
struct State {
    /// The message for the latest scheme.
    latest: Option<String>,
    /// Counts the connections that have ended, so the one waiting knows when it is its turn.
    ended: u64,
}

const DISPLAY_INIT_ID: u64 = 9001;
const OVERVIEW_INIT_ID: u64 = 9002;

static STATE: Mutex<State> = Mutex::new(State { latest: None, ended: 0 });
static CHANGED: Condvar = Condvar::new();
static DISPLAY_TX: Mutex<Option<UiSender<DisplayState>>> = Mutex::new(None);
static OVERVIEW_TX: Mutex<Option<UiSender<Option<String>>>> = Mutex::new(None);

thread_local! {
    static OVERVIEW: Cell<Option<Signal<Option<String>>>> = const { Cell::new(None) };
    static DISPLAY: Cell<Option<Signal<DisplayState>>> = const { Cell::new(None) };
}

/// Shared reactive display state kept synchronized with ShojiWM over IPC.
pub fn display_state() -> Signal<DisplayState> {
    DISPLAY.with(|slot| {
        slot.get().unwrap_or_else(|| {
            let (sig, _) = create_root(|| signal(DisplayState::default()));
            slot.set(Some(sig));
            sig
        })
    })
}

/// The output ShojiWM shows its overview on, while it does.
pub fn overview_output() -> Signal<Option<String>> {
    OVERVIEW.with(|slot| {
        slot.get().unwrap_or_else(|| {
            let (sig, _) = create_root(|| signal(None));
            slot.set(Some(sig));
            sig
        })
    })
}

/// Opens ShojiWM's overview on an output, or closes it. A config without one ignores this.
pub fn toggle_overview(output: &str) {
    let message =
        serde_json::json!({ "method": "overview.toggle", "params": { "monitor": output } });
    let _ = std::thread::Builder::new()
        .name("shojiwm-overview".into())
        .spawn(move || {
            if let Ok(mut stream) = UnixStream::connect(socket()) {
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                let _ = writeln!(stream, "{message}");
            }
        });
}

/// Where the overview is open, when a message from ShojiWM says so.
fn overview_told(msg: &serde_json::Value) -> Option<Option<String>> {
    let said = if msg.get("event").and_then(|v| v.as_str()) == Some("overview.changed") {
        msg.get("payload")
    } else if msg.get("id").and_then(|v| v.as_u64()) == Some(OVERVIEW_INIT_ID) {
        msg.get("result")
    } else {
        None
    };
    said.map(|s| opt_string(s.get("monitor")))
}

/// Sends the scheme whenever it changes, for as long as the shell runs. Call once, from the root,
/// after [`crate::theme::install`].
pub fn share_theme() {
    let _ = display_state();
    let tx = ui_channel(|state: DisplayState| {
        display_state().set(state);
    });
    *DISPLAY_TX.lock().unwrap() = Some(tx);
    let _ = overview_output();
    *OVERVIEW_TX.lock().unwrap() = Some(ui_channel(|on: Option<String>| overview_output().set(on)));

    effect(move || {
        let s = settings().get();
        // The settings, not the picker's draft: ShojiWM and the apps change once it is let go.
        let scheme = scheme_for(&s.seeds(), s.sat, is_dark());
        let message = theme_message(&scheme, is_dark(), s.accent, s.tint);
        STATE.lock().unwrap().latest = Some(message);
        CHANGED.notify_all();
    });
    static START: Once = Once::new();
    START.call_once(|| {
        std::thread::Builder::new()
            .name("shojiwm-theme".into())
            .spawn(keep_connected)
            .ok();
    });
}

fn theme_message(c: &ColorScheme, dark: bool, accent: f32, tint: f32) -> String {
    let roles = [
        ("primary", c.primary),
        ("onPrimary", c.on_primary),
        ("primaryContainer", c.primary_container),
        ("onPrimaryContainer", c.on_primary_container),
        ("secondary", c.secondary),
        ("onSecondary", c.on_secondary),
        ("secondaryContainer", c.secondary_container),
        ("onSecondaryContainer", c.on_secondary_container),
        ("tertiary", c.tertiary),
        ("tertiaryContainer", c.tertiary_container),
        ("onTertiaryContainer", c.on_tertiary_container),
        ("error", c.error),
        ("onError", c.on_error),
        ("errorContainer", c.error_container),
        ("onErrorContainer", c.on_error_container),
        ("surface", c.surface),
        ("surfaceDim", c.surface_dim),
        ("surfaceBright", c.surface_bright),
        ("surfaceContainerLowest", c.surface_container_lowest),
        ("surfaceContainerLow", c.surface_container_low),
        ("surfaceContainer", c.surface_container),
        ("surfaceContainerHigh", c.surface_container_high),
        ("surfaceContainerHighest", c.surface_container_highest),
        ("onSurface", c.on_surface),
        ("onSurfaceVariant", c.on_surface_variant),
        ("inverseSurface", c.inverse_surface),
        ("inverseOnSurface", c.inverse_on_surface),
        ("outline", c.outline),
        ("outlineVariant", c.outline_variant),
        ("scrim", c.scrim),
    ];
    let mut params = serde_json::Map::new();
    params.insert("dark".into(), dark.into());
    // How much color goes into the glass and how solid it is; 0.5 and 0.42 are the looks of before.
    params.insert("accent".into(), (((accent * 100.0).round() / 100.0) as f64).into());
    params.insert("tint".into(), (((tint * 100.0).round() / 100.0) as f64).into());
    for (name, color) in roles {
        params.insert(name.into(), format!("#{:06x}", hex_of(color)).into());
    }
    serde_json::json!({ "method": "theme.set", "params": params }).to_string()
}

/// Connects, and again whenever the connection ends: soon after a reload, less and less often
/// while there is no ShojiWM to connect to.
fn keep_connected() {
    let mut wait = Duration::from_millis(500);
    loop {
        if let Ok(stream) = UnixStream::connect(socket()) {
            wait = Duration::from_millis(500);
            serve(stream);
        }
        std::thread::sleep(wait);
        wait = (wait * 2).min(Duration::from_secs(30));
    }
}

/// Returns whether an output connector name refers to an internal laptop panel.
pub fn is_internal_output_name(name: &str) -> bool {
    name.starts_with("eDP") || name.starts_with("LVDS") || name.starts_with("DSI")
}

/// Metadata and state for a single physically connected output reported by ShojiWM.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DisplayOutput {
    pub name: String,
    pub internal: bool,
    pub enabled: bool,
    pub state: String,
    pub make: Option<String>,
    pub model: Option<String>,
    pub description: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub refresh_hz: Option<f64>,
    pub scale: Option<f64>,
    pub hdr_supported: bool,
    pub hdr_active: bool,
}

impl DisplayOutput {
    /// Short display label suitable for tile subtitles and compact summaries.
    pub fn short_name(&self) -> String {
        if self.internal {
            return "Built-in".into();
        }
        if let Some(model) = self.model.as_deref().map(str::trim)
            && !model.is_empty()
            && !model.eq_ignore_ascii_case("unknown")
            && model != self.name
        {
            return model.to_owned();
        }
        self.name.clone()
    }

    /// Descriptive display title including the connector name.
    pub fn display_title(&self) -> String {
        if self.internal {
            return format!("Built-in display · {}", self.name);
        }
        if let Some(model) = self.model.as_deref().map(str::trim)
            && !model.is_empty()
            && !model.eq_ignore_ascii_case("unknown")
            && model != self.name
        {
            return format!("{model} · {}", self.name);
        }
        self.name.clone()
    }

    /// Formatted resolution and refresh rate (e.g. `"2560×1600 · 165 Hz"`).
    pub fn resolution_summary(&self) -> Option<String> {
        let (w, h) = (self.width?, self.height?);
        match self.refresh_hz {
            Some(hz) if hz > 0.0 => Some(format!("{w}×{h} · {hz:.0} Hz")),
            _ => Some(format!("{w}×{h}")),
        }
    }
}

/// Current display mode, HDR10 setting, and connected outputs reported by ShojiWM.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayState {
    pub loaded: bool,
    pub mode: String,
    pub hdr: bool,
    pub outputs: Vec<DisplayOutput>,
}

impl Default for DisplayState {
    fn default() -> Self {
        Self {
            loaded: false,
            mode: "desk".into(),
            hdr: false,
            outputs: Vec::new(),
        }
    }
}

impl DisplayState {
    pub fn internal(&self) -> Option<&DisplayOutput> {
        self.outputs.iter().find(|o| o.internal)
    }

    pub fn external(&self) -> Option<&DisplayOutput> {
        self.outputs.iter().find(|o| !o.internal)
    }

    pub fn has_external(&self) -> bool {
        self.external().is_some()
    }

    pub fn hdr_supported(&self) -> bool {
        self.outputs.iter().any(|o| !o.internal && o.hdr_supported)
    }

    pub fn hdr_active(&self) -> bool {
        self.outputs.iter().any(|o| !o.internal && o.hdr_active)
    }

    pub fn effective_mode(&self) -> &str {
        if self.has_external() {
            self.mode.as_str()
        } else {
            "bed"
        }
    }
}

fn opt_string(val: Option<&serde_json::Value>) -> Option<String> {
    val.and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub(crate) fn parse_display_state(res: &serde_json::Value) -> DisplayState {
    let mode = res
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("extend")
        .to_owned();
    let hdr = res.get("hdr").and_then(|v| v.as_bool()).unwrap_or(false);
    let raw_outputs = res
        .get("outputs")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut outputs = Vec::new();
    for output in raw_outputs {
        let Some(name) = output
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let make = opt_string(output.get("make"));
        if make.as_deref() == Some("ShojiWM") {
            continue;
        }
        let internal = output
            .get("internal")
            .and_then(|v| v.as_bool())
            .unwrap_or_else(|| is_internal_output_name(name));
        let enabled = output
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let state = output
            .get("state")
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if !enabled {
                    if !internal && mode == "mirror" {
                        "mirror".to_owned()
                    } else {
                        "off".to_owned()
                    }
                } else {
                    "active".to_owned()
                }
            });
        let res_obj = output.get("resolution");
        let width = res_obj
            .and_then(|r| r.get("width"))
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok());
        let height = res_obj
            .and_then(|r| r.get("height"))
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok());
        let refresh_hz = res_obj
            .and_then(|r| r.get("refreshRate"))
            .and_then(|v| v.as_f64());
        outputs.push(DisplayOutput {
            name: name.to_owned(),
            internal,
            enabled,
            state,
            make,
            model: opt_string(output.get("model")),
            description: opt_string(output.get("description")),
            width,
            height,
            refresh_hz,
            scale: output.get("scale").and_then(|v| v.as_f64()),
            hdr_supported: output
                .get("hdrSupported")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            hdr_active: output
                .get("hdrActive")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        });
    }
    outputs.sort_by_key(|o| !o.internal);
    DisplayState {
        loaded: true,
        mode,
        hdr,
        outputs,
    }
}

fn wait_reply(
    lines: &mut std::io::Lines<BufReader<UnixStream>>,
    want_id: u64,
) -> Option<serde_json::Value> {
    for line in lines.by_ref().flatten() {
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(msg) = serde_json::from_str::<serde_json::Value>(&line)
            && msg.get("id").and_then(|v| v.as_u64()) == Some(want_id)
        {
            return msg.get("result").cloned();
        }
    }
    None
}

fn rpc_display(set_params: Option<serde_json::Value>) -> Option<DisplayState> {
    let stream = UnixStream::connect(socket()).ok()?;
    let timeout = Some(Duration::from_millis(500));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);
    let reader = stream.try_clone().ok()?;
    let mut writer = stream;
    let mut lines = BufReader::new(reader).lines();

    let mut next_id = 1_u64;
    if let Some(params) = set_params {
        let req = serde_json::json!({
            "id": next_id,
            "method": "display.set",
            "params": params,
        });
        writeln!(writer, "{req}").ok()?;
        writer.flush().ok()?;
        wait_reply(&mut lines, next_id)?;
        next_id += 1;
    }

    let get_req = serde_json::json!({ "id": next_id, "method": "display.get" });
    writeln!(writer, "{get_req}").ok()?;
    writer.flush().ok()?;
    let result = wait_reply(&mut lines, next_id)?;
    Some(parse_display_state(&result))
}

enum DisplaySink {
    Global(UiSender<DisplayState>),
    Local(UiSender<Option<DisplayState>>),
}

impl DisplaySink {
    fn send(&self, state: Option<DisplayState>) {
        let Some(state) = state else {
            return;
        };
        match self {
            Self::Global(tx) => tx.send(state),
            Self::Local(tx) => tx.send(Some(state)),
        }
    }
}

fn display_sink() -> DisplaySink {
    if let Some(tx) = DISPLAY_TX.lock().unwrap().as_ref().cloned() {
        DisplaySink::Global(tx)
    } else {
        DisplaySink::Local(ui_channel(|res: Option<DisplayState>| {
            if let Some(state) = res {
                display_state().set(state);
            }
        }))
    }
}

/// Refreshes ShojiWM's current display mode & HDR state into [`display_state`] off the UI thread.
pub fn refresh_display() {
    let sink = display_sink();
    let _ = std::thread::Builder::new()
        .name("shojiwm-display-get".into())
        .spawn(move || sink.send(rpc_display(None)));
}

/// Updates ShojiWM's display mode and/or external HDR10 state off the UI thread.
pub fn set_display(mode: Option<String>, hdr: Option<bool>) {
    let mut params = serde_json::Map::new();
    if let Some(m) = mode {
        params.insert("mode".into(), serde_json::Value::String(m));
    }
    if let Some(h) = hdr {
        params.insert("hdr".into(), serde_json::Value::Bool(h));
    }
    let sink = display_sink();
    let _ = std::thread::Builder::new()
        .name("shojiwm-display-set".into())
        .spawn(move || sink.send(rpc_display(Some(serde_json::Value::Object(params)))));
}

fn handle_incoming_line(line: &str) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return;
    }
    let Ok(msg) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return;
    };
    if let Some(on) = overview_told(&msg) {
        if let Some(tx) = OVERVIEW_TX.lock().unwrap().as_ref().cloned() {
            tx.send(on);
        }
        return;
    }
    let payload = if msg.get("event").and_then(|v| v.as_str()) == Some("display.changed") {
        msg.get("payload")
    } else if msg.get("id").and_then(|v| v.as_u64()) == Some(DISPLAY_INIT_ID) {
        msg.get("result")
    } else {
        None
    };
    if let Some(val) = payload {
        let state = parse_display_state(val);
        if let Some(tx) = DISPLAY_TX.lock().unwrap().as_ref().cloned() {
            tx.send(state);
        }
    }
}

/// Sends the scheme now and each time it changes, and keeps display state synchronized,
/// until the connection ends.
fn serve(mut stream: UnixStream) {
    let Ok(reader) = stream.try_clone() else {
        return;
    };
    let init_req = serde_json::json!({ "id": DISPLAY_INIT_ID, "method": "display.get" });
    let overview_req = serde_json::json!({ "id": OVERVIEW_INIT_ID, "method": "overview.get" });
    if writeln!(stream, "{init_req}\n{overview_req}").is_err() || stream.flush().is_err() {
        return;
    }
    let mine = STATE.lock().unwrap().ended;
    std::thread::spawn(move || {
        let mut lines = BufReader::new(reader);
        let mut line = String::new();
        while matches!(lines.read_line(&mut line), Ok(n) if n > 0) {
            handle_incoming_line(&line);
            line.clear();
        }
        STATE.lock().unwrap().ended += 1;
        CHANGED.notify_all();
    });
    let mut sent: Option<String> = None;
    let mut state = STATE.lock().unwrap();
    loop {
        if state.ended != mine {
            return;
        }
        match &state.latest {
            Some(latest) if sent.as_ref() != Some(latest) => {
                let message = latest.clone();
                drop(state);
                if writeln!(stream, "{message}").is_err() {
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                    // The reader ends too, and counts it.
                    let mut state = STATE.lock().unwrap();
                    while state.ended == mine {
                        state = CHANGED.wait(state).unwrap();
                    }
                    return;
                }
                sent = Some(message);
                state = STATE.lock().unwrap();
            }
            _ => state = CHANGED.wait(state).unwrap(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hears_where_the_overview_is_open() {
        let told = |line: &str| overview_told(&serde_json::from_str(line).unwrap());
        let event = r#"{"event":"overview.changed","payload":{"monitor":"DP-2"}}"#;
        assert_eq!(told(event), Some(Some("DP-2".into())));
        let closed = r#"{"event":"overview.changed","payload":{"monitor":null}}"#;
        assert_eq!(told(closed), Some(None));
        assert_eq!(told(r#"{"id":9002,"result":{"monitor":null}}"#), Some(None));
        // Another message, or a config without an overview.
        assert_eq!(told(r#"{"event":"display.changed","payload":{}}"#), None);
        assert_eq!(told(r#"{"id":9002,"error":"unknown method"}"#), None);
    }

    #[test]
    fn parses_disabled_external_display_in_bed_mode() {
        let json = serde_json::json!({
            "mode": "bed",
            "hdr": true,
            "outputs": [
                {
                    "name": "DP-2",
                    "internal": false,
                    "enabled": false,
                    "state": "off",
                    "make": "LG",
                    "model": "27GR95QE",
                    "resolution": { "width": 2560, "height": 1440, "refreshRate": 240.0 },
                    "hdrSupported": true,
                    "hdrActive": false
                },
                {
                    "name": "eDP-1",
                    "internal": true,
                    "enabled": true,
                    "state": "active",
                    "make": "AUO",
                    "model": "0x1234",
                    "resolution": { "width": 2560, "height": 1600, "refreshRate": 165.0 },
                    "hdrSupported": false,
                    "hdrActive": false
                }
            ]
        });
        let state = parse_display_state(&json);
        assert!(state.loaded);
        assert!(state.has_external());
        assert_eq!(state.effective_mode(), "bed");
        assert!(state.hdr_supported());
        assert!(!state.hdr_active());
        // Internal output sorts first
        assert_eq!(state.outputs[0].name, "eDP-1");
        let ext = state.external().unwrap();
        assert_eq!(ext.name, "DP-2");
        assert_eq!(ext.state, "off");
        assert_eq!(ext.short_name(), "27GR95QE");
        assert_eq!(ext.display_title(), "27GR95QE · DP-2");
        assert_eq!(ext.resolution_summary().as_deref(), Some("2560×1440 · 240 Hz"));
    }

    #[test]
    fn parses_mirrored_and_unplugged_and_filters_headless() {
        let mirrored = serde_json::json!({
            "mode": "mirror",
            "hdr": true,
            "outputs": [
                { "name": "eDP-1", "enabled": true, "hdrSupported": false, "hdrActive": false },
                { "name": "DP-2", "enabled": false, "state": "mirror", "hdrSupported": true, "hdrActive": false },
                { "name": "HEADLESS-1", "make": "ShojiWM", "model": "Headless", "enabled": true }
            ]
        });
        let m = parse_display_state(&mirrored);
        assert!(m.has_external());
        assert_eq!(m.effective_mode(), "mirror");
        assert_eq!(m.outputs.len(), 2);
        assert_eq!(m.external().unwrap().state, "mirror");

        let unplugged = serde_json::json!({
            "mode": "desk",
            "hdr": true,
            "outputs": [
                {
                    "name": "eDP-1",
                    "internal": true,
                    "enabled": true,
                    "state": "active",
                    "resolution": { "width": 2560, "height": 1600, "refreshRate": 165.0 },
                    "hdrSupported": false,
                    "hdrActive": false
                }
            ]
        });
        let u = parse_display_state(&unplugged);
        assert!(!u.has_external());
        assert_eq!(u.effective_mode(), "bed");
        assert_eq!(
            u.internal().unwrap().display_title(),
            "Built-in display · eDP-1"
        );
    }
}
