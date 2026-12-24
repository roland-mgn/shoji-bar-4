//! All that can be tried, and what it needs.

use crate::engine::Ctx;
use crate::sources::{ai, capture, cargo, copy, download, gpu, notify, player, scripted};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Cargo,
    Transfers,
    Ai,
    Player,
    Capture,
    Gpu,
    Scripted,
    Together,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::Cargo,
        Kind::Transfers,
        Kind::Ai,
        Kind::Player,
        Kind::Capture,
        Kind::Gpu,
        Kind::Scripted,
        Kind::Together,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Cargo => "Rust builds",
            Self::Transfers => "Downloads",
            Self::Ai => "AI sessions",
            Self::Player => "Music",
            Self::Capture => "Recording",
            Self::Gpu => "NVIDIA card",
            Self::Scripted => "Scripts",
            Self::Together => "Several",
        }
    }

    /// Something to know about all of them.
    pub fn note(self) -> Option<&'static str> {
        match self {
            Self::Cargo => Some("Runs in the background with two crates at a time."),
            Self::Transfers => Some(
                "The bar's pause button only reaches real downloads in Zen, and copies.",
            ),
            Self::Ai => Some("Messages like those of the real assistants. No AI is asked anything."),
            Self::Capture => Some("Nothing is recorded or shown to anyone."),
            Self::Gpu => Some(
                "A card that is too hot can't be tried here. For that: DEMO_GPU=1,heat with shoji-bar-4 preview.",
            ),
            _ => None,
        }
    }
}

type Start = fn(&Ctx) -> Result<(), String>;

pub struct Scenario {
    pub id: &'static str,
    pub kind: Kind,
    pub name: &'static str,
    pub text: &'static str,
    /// About how long it takes, without the time its files stay.
    pub secs: u64,
    /// Its files stay for a while after it.
    pub keeps: bool,
    /// Can't go on beside another of its kind.
    pub alone: bool,
    /// Programs it can't do without.
    pub programs: &'static [&'static str],
    /// The bar's settings that have to be on.
    pub settings: &'static [&'static str],
    pub run: Start,
    /// Others it stands for.
    pub starts: &'static [&'static str],
}

impl PartialEq for Scenario {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl std::fmt::Debug for Scenario {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.id)
    }
}

const fn new(id: &'static str, kind: Kind, name: &'static str, text: &'static str, secs: u64, run: Start) -> Scenario {
    let (alone, programs, settings): (bool, &[&str], &[&str]) = match kind {
        Kind::Cargo => (true, &["cargo", "rustc"], &["cargo"]),
        Kind::Transfers => (false, &[], &["progress"]),
        Kind::Ai => (false, &[], &["ai"]),
        Kind::Player => (true, &["pw-cat"], &["media"]),
        Kind::Capture => (true, &[], &["privacy"]),
        Kind::Gpu => (true, &[], &["gpu"]),
        Kind::Scripted => (false, &[], &["ipc"]),
        Kind::Together => (false, &[], &[]),
    };
    Scenario { id, kind, name, text, secs, keeps: false, alone, programs, settings, run, starts: &[] }
}

impl Scenario {
    const fn keeps(mut self) -> Self {
        self.keeps = true;
        self
    }
    const fn with(mut self, programs: &'static [&'static str]) -> Self {
        self.programs = programs;
        self
    }
    const fn on(mut self, settings: &'static [&'static str]) -> Self {
        self.settings = settings;
        self
    }
}

const fn several(id: &'static str, name: &'static str, text: &'static str, starts: &'static [&'static str]) -> Scenario {
    let mut s = new(id, Kind::Together, name, text, 0, nothing);
    s.starts = starts;
    s
}

fn nothing(_: &Ctx) -> Result<(), String> {
    Ok(())
}

const ZEN: &[&str] = &["progress", "progress_zen"];
const KIO: &[&str] = &["progress", "progress_kio"];
const CODE: &[&str] = &["ai", "ai_claude_code"];
const WEB: &[&str] = &["ai", "ai_web"];

pub static ALL: &[Scenario] = &[
    // Builds
    new("cargo-works", Kind::Cargo, "A build that works", "Compiles a small program of 8 crates. Run and Show in folder work.", 25, cargo::works).keeps(),
    new("cargo-warnings", Kind::Cargo, "With warnings", "Two of the crates have code the compiler warns about.", 25, cargo::warnings).keeps(),
    new("cargo-error", Kind::Cargo, "A mistake in the code", "The build fails in the middle. The error can be copied.", 20, cargo::error).keeps(),
    new("cargo-tests", Kind::Cargo, "Tests that pass", "Builds and runs three tests that take their time.", 32, cargo::tests_pass).keeps(),
    new("cargo-tests-fail", Kind::Cargo, "A test that fails", "All is built, and the last of three tests fails.", 32, cargo::tests_fail).keeps(),
    new("cargo-run", Kind::Cargo, "Build and run", "The pill is done as soon as the program starts.", 35, cargo::run).keeps(),
    new("cargo-stopped", Kind::Cargo, "Stopped halfway", "Ends the build after six seconds, as Ctrl+C does. The pill just leaves.", 11, cargo::stopped),
    new("cargo-claude", Kind::Cargo, "Started by Claude Code", "The same build, with Claude Code named as who started it.", 25, cargo::by_claude).keeps(),
    // Transfers
    new("download", Kind::Transfers, "A download", "Writes a 25 MB picture at changing speed. Open, Show in folder and dragging work.", 18, download::normal).keeps().on(ZEN),
    new("download-quick", Kind::Transfers, "A tiny one", "There at once, and still gets its pill.", 1, download::quick).keeps().on(ZEN),
    new("download-program", Kind::Transfers, "A program", "A harmless script, which the island offers to run.", 1, download::program).keeps().on(ZEN),
    new("download-unknown", Kind::Transfers, "Size not known", "Nobody can say how far it is.", 16, download::unknown).keeps().on(ZEN),
    new("download-paused", Kind::Transfers, "Paused in the middle", "Waits for eight seconds and goes on by itself.", 24, download::paused).keeps().on(ZEN),
    new("download-failed", Kind::Transfers, "Connection lost", "Breaks off after the first half.", 30, download::failed).on(ZEN),
    new("download-long", Kind::Transfers, "A very long name", "For how the pill and the island cut it off.", 24, download::second).keeps().on(ZEN),
    new("download-japanese", Kind::Transfers, "A Japanese name", "A quicker one of the same size.", 12, download::third).keeps().on(ZEN),
    new("download-zen", Kind::Transfers, "A real one in Zen", "Opens a page from this computer in Zen. Click Download there; the file is deleted from your Downloads folder after two minutes.", 180, download::in_zen).keeps().with(&["zen-browser"]).on(ZEN),
    new("copy", Kind::Transfers, "Copying a file", "Copies 25 MB as Dolphin would. Pause and cancel work from the island.", 20, copy::works).keeps().on(KIO),
    new("copy-failed", Kind::Transfers, "No room for the copy", "Stops halfway and says that the disk is full, which it isn't.", 34, copy::fails).on(KIO),
    new("notification", Kind::Transfers, "A notification with progress", "Goes from 0 to 100% and is closed after.", 21, notify::progress).on(&["progress", "progress_dbus"]),
    // AI
    new("ai-story", Kind::Ai, "Claude Code, a whole session", "Works through five steps, asks a question and for permission, and is done.", 45, ai::story).on(CODE),
    new("ai-question", Kind::Ai, "Claude Code asks something", "A long question that waits for an answer.", 25, ai::question).on(CODE),
    new("ai-approval", Kind::Ai, "Claude Code needs permission", "Waits for a yes to run a command.", 25, ai::approval).on(CODE),
    new("ai-plan", Kind::Ai, "Claude Code has a plan", "Waits for the plan to be looked at.", 25, ai::plan).on(CODE),
    new("ai-three", Kind::Ai, "Three sessions in one pill", "One asks and one is done before the others. A middle click goes through them.", 39, ai::three).on(CODE),
    new("ai-desktop", Kind::Ai, "Claude Desktop", "Works, asks a question and is done, with steps.", 28, ai::desktop).on(&["ai", "ai_claude_desktop"]),
    new("ai-codex", Kind::Ai, "Codex", "Runs three commands and is done.", 21, ai::codex).on(&["ai", "ai_codex"]),
    new("ai-antigravity", Kind::Ai, "Antigravity", "Works, asks a question and is done, with steps.", 28, ai::antigravity).on(&["ai", "ai_antigravity"]),
    new("ai-chatgpt", Kind::Ai, "ChatGPT", "As from its page: works, asks a question and is done.", 28, ai::chatgpt).on(WEB),
    new("ai-gemini", Kind::Ai, "Gemini", "As from its page: works, asks a question and is done.", 28, ai::gemini).on(WEB),
    new("ai-claude-web", Kind::Ai, "Claude.ai", "As from its page: works, asks a question and is done.", 28, ai::claude_web).on(WEB),
    new("ai-other", Kind::Ai, "One the bar doesn't know", "Gets the general sign and color.", 28, ai::other),
    // Music
    new("music", Kind::Player, "Three songs", "Without a sound. The island's buttons work.", 45, player::silent),
    new("music-sound", Kind::Player, "With a beat", "Plays a quiet beat, for the light behind the player.", 45, player::with_sound),
    new("music-changes", Kind::Player, "Songs change", "The next song every eight seconds, each with another cover.", 32, player::changes),
    new("music-paused", Kind::Player, "Pause and play", "Changes every seven seconds.", 28, player::paused),
    new("music-unnamed", Kind::Player, "No artist or cover", "As from a recording.", 25, player::no_artist),
    new("music-long", Kind::Player, "Long and Japanese names", "First a very long title and artist, then Japanese ones.", 24, player::long_names),
    new("music-two", Kind::Player, "A song and a browser tab", "Quiet rain, as if from a tab, has a pill beside the song's.", 25, player::two),
    // Recording
    new("capture-all", Kind::Capture, "One after another", "Microphone, then camera, then screen, for the pill to grow.", 32, capture::all).with(&["pactl", "pw-cat", "gst-launch-1.0", "pw-link"]),
    new("capture-microphone", Kind::Capture, "Microphone", "Listens to a silent one made for this, not to yours.", 20, capture::microphone).with(&["pactl", "pw-cat"]),
    new("capture-muted", Kind::Capture, "Muted microphone", "The same, muted.", 20, capture::muted).with(&["pactl", "pw-cat"]),
    new("capture-camera", Kind::Capture, "Camera", "Has your camera open but takes no picture.", 20, capture::camera),
    new("capture-screen", Kind::Capture, "Screen", "Shares a test picture, not your screen.", 21, capture::screen).with(&["gst-launch-1.0", "pw-link"]),
    // NVIDIA
    new("gpu-awake", Kind::Gpu, "Awake", "Asks the card how it is, which wakes it, and nothing more.", 20, gpu::awake).with(&["nvidia-smi"]),
    new("gpu-light", Kind::Gpu, "A little work", "Scales 20 pictures a second.", 30, gpu::light).with(&["ffmpeg"]),
    new("gpu-full", Kind::Gpu, "All it can", "Full load for 30 seconds. The fans may start.", 30, gpu::full).with(&["ffmpeg"]),
    // Scripts
    new("script-text", Kind::Scripted, "Only text", "A tea timer.", 20, scripted::text),
    new("script-progress", Kind::Scripted, "With progress", "From 0 to 100%, then done.", 26, scripted::progress),
    new("script-looks", Kind::Scripted, "Icons and colors", "Four of them in turn. The last is too dark, and the bar should make it lighter.", 20, scripted::looks),
    new("script-ends", Kind::Scripted, "Ends by itself", "The bar takes it away after ten seconds.", 12, scripted::runs_out),
    // Several
    several("all", "Everything", "More pills than fit, so that the rest wait behind one. Without a sound.",
        &["cargo-works", "download", "copy", "ai-story", "ai-codex", "ai-chatgpt", "music", "capture-all", "gpu-light", "script-progress"]),
    several("urgent", "What needs you", "A question from Claude Code while a build fails and a song plays.",
        &["ai-question", "cargo-error", "music"]),
    several("downloads", "Three downloads at once", "They share one pill. A middle click goes through them.",
        &["download", "download-long", "download-japanese"]),
    several("assistants", "All assistants", "Seven of them at once, each with its own pill.",
        &["ai-story", "ai-desktop", "ai-codex", "ai-antigravity", "ai-chatgpt", "ai-gemini", "ai-claude-web"]),
];

pub fn by_id(id: &str) -> Option<&'static Scenario> {
    ALL.iter().find(|s| s.id == id)
}

/// All that one starts, itself if that is all.
pub fn parts(s: &'static Scenario) -> Vec<&'static Scenario> {
    if s.starts.is_empty() {
        return vec![s];
    }
    s.starts.iter().filter_map(|id| by_id(id)).collect()
}

/// Why one can't be started now, if so.
pub fn obstacle(s: &'static Scenario, settings: &serde_json::Value) -> Option<String> {
    for p in parts(s) {
        if let Some(program) = p.programs.iter().find(|p| !crate::sources::has(p)) {
            return Some(format!("Needs {program}, which isn't installed."));
        }
        if !crate::bar::is_on(settings, p.settings) {
            return Some(if s.starts.is_empty() {
                "This pill is off in the bar's settings.".into()
            } else {
                format!("“{}” is off in the bar's settings.", p.kind.name())
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scenario_can_be_found_and_started() {
        for (i, s) in ALL.iter().enumerate() {
            assert!(ALL[i + 1..].iter().all(|o| o.id != s.id), "{} is there twice", s.id);
            assert_eq!(parts(s).len(), s.starts.len().max(1), "{} starts something unknown", s.id);
            assert!(parts(s).iter().all(|p| p.starts.is_empty()));
            assert!(s.secs > 0 || !s.starts.is_empty());
        }
        for k in Kind::ALL {
            assert!(ALL.iter().any(|s| s.kind == k));
        }
    }

    #[test]
    fn nothing_stops_another_of_the_same_group() {
        for s in ALL {
            let parts = parts(s);
            for (i, p) in parts.iter().enumerate() {
                assert!(!p.alone || parts[i + 1..].iter().all(|o| o.kind != p.kind), "{}", s.id);
            }
        }
    }
}
