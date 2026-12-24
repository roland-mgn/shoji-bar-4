//! Follows the `cargo` builds of this user, whoever starts them, without touching them or how
//! cargo is set up.
//!
//! An `inotify` watch on the cargo binary wakes a thread when cargo runs, so nothing happens while
//! nothing builds. While something does, once a second it reads
//! - the fingerprints cargo keeps in the build folder: which crates it compiled since it started,
//!   how long each took, now and the time before, and what the compiler said about them;
//! - `/proc`: what runs below cargo, its memory and processor time;
//! - the unit graph of the same command, for which crates are still to come.

use crate::inotify::{add_watch, parse_inotify_events};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};

/// Builds with less to do than this are never shown.
const WORTH_IT: Duration = Duration::from_millis(1500);
/// How often a build is looked at.
const EACH: Duration = Duration::from_millis(1000);
/// What a crate is taken to need that was never compiled here before, in seconds.
const NEW_CRATE: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Build,
    Run,
    Install,
    Test,
    Bench,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Before the first crate, also while it downloads or waits for another build.
    #[default]
    Preparing,
    Compiling,
    Linking,
    /// The tests are built and run.
    Testing,
    Done,
    Failed,
    /// Its tests are built but not all pass.
    TestsFailed,
    Stopped,
}

impl Phase {
    pub fn ended(self) -> bool {
        matches!(
            self,
            Self::Done | Self::Failed | Self::TestsFailed | Self::Stopped
        )
    }

    pub fn failed(self) -> bool {
        matches!(self, Self::Failed | Self::TestsFailed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Lib,
    Bin,
    Script,
    Test,
}

/// What the compiler is at with a crate, from the names of its threads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Reading,
    Optimizing,
    /// Optimizing all crates of a program together.
    Joining,
}

/// A crate that is compiled in this build, or was.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub name: String,
    pub kind: Kind,
    /// Seconds after the build.
    pub begun: f32,
    /// In seconds, so far or in all.
    pub took: f32,
    /// How long it took the time before.
    pub usual: Option<f32>,
    pub done: bool,
    pub failed: bool,
    pub warnings: u32,
    pub stage: Stage,
}

impl Piece {
    /// When it was there, in seconds after the build began.
    pub fn end(&self) -> f32 {
        self.begun + self.took
    }
}

/// Something the compiler doesn't like.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub message: String,
    /// "src/aura.rs:120"
    pub place: Option<String>,
    /// All of it, as cargo shows it.
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Build {
    pub pid: u32,
    /// The project's folder.
    pub root: PathBuf,
    pub name: String,
    pub what: What,
    /// "release"
    pub profile: String,
    /// The AI that started it, as in `AiProvider::from_slug`.
    pub starter: Option<String>,
    pub phase: Phase,
    pub started: Instant,
    pub took: Option<Duration>,
    /// In the order they started.
    pub pieces: Vec<Piece>,
    /// How many are compiled in all, as far as is known.
    pub expected: usize,
    /// How many of those are what it is for: programs and tests.
    pub programs: usize,
    /// How many are there already from before.
    pub reused: usize,
    /// 0 to 1, never back.
    pub ratio: f32,
    pub left: Option<Duration>,
    /// How long the same command took the last times.
    pub usual: Option<Duration>,
    pub warnings: u32,
    pub errors: Vec<Problem>,
    /// Processors it keeps busy.
    pub cores: f32,
    /// In bytes.
    pub memory: u64,
    /// It ended before there was anything to show.
    pub brief: bool,
    /// The programs it made, once it is done.
    pub outputs: Vec<PathBuf>,
    /// Where they are.
    pub folder: Option<PathBuf>,
}

impl Build {
    pub fn finished(&self) -> usize {
        self.pieces
            .iter()
            .filter(|p| p.done && p.kind != Kind::Script)
            .count()
    }

    pub fn compiled(&self) -> impl Iterator<Item = &Piece> {
        self.pieces.iter().filter(|p| p.kind != Kind::Script)
    }
}

/// How short memory is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Memory {
    /// How much of it is still there, 0 to 1.
    pub free: f32,
    /// How much of the time something had to wait for it lately, in percent.
    pub waits: f32,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            free: 1.0,
            waits: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub builds: Vec<Build>,
    pub memory: Memory,
}

// ---------------------------------------------------------------------------
// The command
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
struct Command {
    what: What,
    profile: String,
    /// The folder it says to work on, if not the current one.
    manifest: Option<PathBuf>,
    /// What is installed.
    install: Option<String>,
    target_dir: Option<PathBuf>,
    jobs: Option<usize>,
    /// Without what is after `--`.
    args: Vec<String>,
}

/// What a cargo command builds, or `None` if it is not one to show.
fn parse_command(argv: &[String]) -> Option<Command> {
    let args: Vec<String> = argv
        .iter()
        .skip(1)
        .take_while(|a| *a != "--")
        .cloned()
        .collect();
    // The bar's own question to cargo.
    if args
        .iter()
        .any(|a| a == "--unit-graph" || a == "--build-plan")
    {
        return None;
    }
    let mut what = None;
    let mut profile = None;
    let mut out = Command {
        what: What::Build,
        profile: String::new(),
        manifest: None,
        install: None,
        target_dir: None,
        jobs: None,
        args: args.clone(),
    };
    let mut it = args.iter().peekable();
    while let Some(arg) = it.next() {
        let (flag, joined) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with('-') => (f, Some(v.to_owned())),
            _ => (arg.as_str(), None),
        };
        let mut value = || joined.clone().or_else(|| it.next().cloned());
        match flag {
            "--release" | "-r" => profile = Some("release".to_owned()),
            "--profile" => profile = value(),
            "--manifest-path" => out.manifest = value().map(PathBuf::from),
            "--target-dir" => out.target_dir = value().map(PathBuf::from),
            "-j" | "--jobs" => out.jobs = value().and_then(|v| v.parse().ok()),
            // Others that take a value, which is not to be taken for the command.
            "--config" | "-Z" | "-C" | "--color" | "-p" | "--package" | "--exclude" | "--bin"
            | "--example" | "--test" | "--bench" | "-F" | "--features" | "--target"
            | "--message-format" | "--git" | "--branch" | "--tag" | "--rev" | "--path"
            | "--version" | "--root" | "--registry" | "--index" | "--lockfile-path"
            | "--artifact-dir"
                if joined.is_none() =>
            {
                value();
            }
            f if f.starts_with('-') || f.starts_with('+') => {}
            word if what.is_none() => {
                what = Some(match word {
                    "build" | "b" | "rustc" => What::Build,
                    "run" | "r" => What::Run,
                    "install" => What::Install,
                    "test" | "t" => What::Test,
                    "bench" => What::Bench,
                    _ => return None,
                });
            }
            word if what == Some(What::Install) && out.install.is_none() => {
                out.install = Some(word.split('@').next().unwrap_or(word).to_owned());
            }
            _ => {}
        }
    }
    out.what = what?;
    out.profile = match profile.as_deref() {
        Some("dev" | "test") => "debug".into(),
        Some("bench") => "release".into(),
        Some(p) => p.into(),
        None if matches!(out.what, What::Install | What::Bench) => "release".into(),
        None => "debug".into(),
    };
    Some(out)
}

/// The project a folder is in: the outermost one with a lock file, or else with a manifest.
fn project_root(from: &Path) -> PathBuf {
    let up = || from.ancestors().take(12);
    up().find(|d| d.join("Cargo.lock").is_file())
        .or_else(|| up().find(|d| d.join("Cargo.toml").is_file()))
        .unwrap_or(from)
        .to_owned()
}

// ---------------------------------------------------------------------------
// The build folder
// ---------------------------------------------------------------------------

/// The package and what of it: ("ring", "lib-ring"), ("shoji-bar-4", "test-bin-shoji-bar-4").
type UnitKey = (String, String);

/// What the fingerprint of a unit says.
#[derive(Clone, Debug)]
struct Print {
    key: UnitKey,
    begun: SystemTime,
    /// How long it took, once it is there.
    took: Option<f32>,
    output: PathBuf,
}

/// Where cargo puts the program of a unit, if it is one.
fn program_of(print: &Print) -> Option<PathBuf> {
    // In "<profile>/build/<package>/<hash>/fingerprint/", or in the older layout in
    // "<profile>/.fingerprint/<package>-<hash>/".
    let dir = print.output.parent()?;
    let up = if dir.file_name()? == "fingerprint" { 4 } else { 2 };
    let profile = dir.ancestors().nth(up)?;
    let stem = &print.key.1;
    if let Some(name) = stem.strip_prefix("example-") {
        return Some(profile.join("examples").join(name));
    }
    Some(profile.join(stem.strip_prefix("bin-")?))
}

fn kind_of(stem: &str) -> Option<Kind> {
    if stem.starts_with("run-build-script") {
        None
    } else if stem.starts_with("build-script") {
        Some(Kind::Script)
    } else if stem.starts_with("test-") || stem.starts_with("bench-") {
        Some(Kind::Test)
    } else if stem.starts_with("bin-") || stem.starts_with("example-") {
        Some(Kind::Bin)
    } else if stem.starts_with("doc") {
        None
    } else {
        Some(Kind::Lib)
    }
}

/// The units in a fingerprint folder. `package` is what they are of.
fn read_prints(dir: &Path, package: &str, out: &mut Vec<Print>) {
    let Ok(begun) = fs::metadata(dir.join("invoked.timestamp")).and_then(|m| m.modified()) else {
        return;
    };
    let Ok(files) = fs::read_dir(dir) else {
        return;
    };
    let mut stems = HashSet::new();
    for file in files.flatten() {
        let name = file.file_name();
        let name = name.to_string_lossy();
        if name == "invoked.timestamp" {
            continue;
        }
        let stem = name
            .strip_prefix("output-")
            .or_else(|| name.strip_prefix("dep-"))
            .unwrap_or(&name);
        stems.insert(stem.strip_suffix(".json").unwrap_or(stem).to_owned());
    }
    for stem in stems {
        // Cargo empties this file when it starts and fills it when all went well.
        let took = fs::metadata(dir.join(&stem))
            .ok()
            .filter(|m| m.len() > 0)
            .and_then(|m| m.modified().ok()?.duration_since(begun).ok())
            .map(|d| d.as_secs_f32());
        out.push(Print {
            output: dir.join(format!("output-{stem}")),
            key: (package.to_owned(), stem),
            begun,
            took,
        });
    }
}

/// All units of a profile's folder, which cargo has laid out in two ways.
fn scan(profile_dir: &Path) -> Vec<Print> {
    let mut out = Vec::new();
    let entries = |dir: &Path| {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| (e.path(), e.file_name().to_string_lossy().into_owned()))
            .collect::<Vec<_>>()
    };
    for (dir, name) in entries(&profile_dir.join(".fingerprint")) {
        // "ring-3c0dbcc038858681"
        let package = name.rsplit_once('-').map_or(name.as_str(), |(p, _)| p);
        read_prints(&dir, package, &mut out);
    }
    for (package_dir, package) in entries(&profile_dir.join("build")) {
        for (unit, _) in entries(&package_dir) {
            read_prints(&unit.join("fingerprint"), &package, &mut out);
        }
    }
    out
}

/// The profile's folder an `--out-dir` is in, and its name.
fn profile_dir_of(out_dir: &Path) -> Option<PathBuf> {
    // <profile>/build/<package>/<hash>/out, or <profile>/deps, or <profile>/build/<package>-<hash>
    out_dir
        .ancestors()
        .skip(1)
        .take(5)
        .find(|d| {
            out_dir
                .strip_prefix(d)
                .is_ok_and(|rest| rest.starts_with("build") || rest.starts_with("deps"))
        })
        .map(Path::to_owned)
}

// ---------------------------------------------------------------------------
// What the compiler says
// ---------------------------------------------------------------------------

/// Text without the codes that color it in a terminal.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // Up to the letter that ends the code.
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// How many warnings and which errors are in what cargo keeps of a crate's messages.
fn read_messages(raw: &str) -> (u32, Vec<Problem>) {
    let mut warnings = 0;
    let mut errors = Vec::new();
    for line in raw.lines() {
        let Ok(m) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let text = |k: &str| m.get(k).and_then(|v| v.as_str()).unwrap_or("");
        if text("$message_type") != "diagnostic" {
            continue;
        }
        let spans = m.get("spans").and_then(|s| s.as_array());
        let span = spans.and_then(|s| {
            s.iter()
                .find(|s| s.get("is_primary").and_then(|p| p.as_bool()) == Some(true))
                .or_else(|| s.first())
        });
        let message = text("message");
        match text("level") {
            // The last one only counts the others.
            "warning" if !message.ends_with(" emitted") => warnings += 1,
            "error" | "error: internal compiler error"
                if !message.starts_with("aborting due to") =>
            {
                errors.push(Problem {
                    message: message.lines().next().unwrap_or("").to_owned(),
                    place: span.and_then(|s| {
                        Some(format!(
                            "{}:{}",
                            s.get("file_name")?.as_str()?,
                            s.get("line_start")?.as_u64()?
                        ))
                    }),
                    text: plain(text("rendered")).trim_end().to_owned(),
                });
            }
            _ => {}
        }
    }
    (warnings, errors)
}

// ---------------------------------------------------------------------------
// What is still to come
// ---------------------------------------------------------------------------

/// The crates of a command and what each needs.
#[derive(Clone, Debug, Default)]
struct Graph {
    units: Vec<(UnitKey, Vec<usize>)>,
}

impl Graph {
    fn parse(raw: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(raw).ok()?;
        let units = v
            .get("units")?
            .as_array()?
            .iter()
            .map(|u| {
                let text = |v: Option<&serde_json::Value>| {
                    v.and_then(|v| v.as_str()).unwrap_or("").to_owned()
                };
                let target = u.get("target");
                let name = text(target.and_then(|t| t.get("name")));
                let kind = target
                    .and_then(|t| t.get("kind")?.as_array()?.first()?.as_str())
                    .unwrap_or("lib");
                let base = match kind {
                    "bin" | "example" | "test" | "bench" => {
                        // An integration test is one by itself, `test-integration-test-x`.
                        match kind {
                            "test" => format!("integration-test-{name}"),
                            k => format!("{k}-{name}"),
                        }
                    }
                    "custom-build" => format!("build-script-{name}"),
                    _ => format!("lib-{name}"),
                };
                let stem = match text(u.get("mode")).as_str() {
                    "test" => format!("test-{base}"),
                    "run-custom-build" => format!("run-{base}"),
                    _ => base,
                };
                let deps = u
                    .get("dependencies")
                    .and_then(|d| d.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|d| Some(d.get("index")?.as_u64()? as usize))
                    .collect();
                ((package_name(&text(u.get("pkg_id"))), stem), deps)
            })
            .collect();
        Some(Self { units })
    }

    /// Crates, without what only prepares them.
    fn crates(&self) -> usize {
        self.units
            .iter()
            .filter(|((_, stem), _)| !matches!(kind_of(stem), None | Some(Kind::Script)))
            .count()
    }

    /// Units of which there were too few before the build, so they are compiled in it. `begun` are
    /// known already.
    fn missing(&self, there: &HashMap<UnitKey, usize>, begun: &[UnitKey]) -> Vec<UnitKey> {
        let count = |keys: &mut dyn Iterator<Item = UnitKey>| {
            keys.fold(HashMap::<UnitKey, usize>::new(), |mut m, k| {
                *m.entry(k).or_default() += 1;
                m
            })
        };
        let begun = count(&mut begun.iter().cloned());
        let of = |m: &HashMap<UnitKey, usize>, k: &UnitKey| m.get(k).copied().unwrap_or(0);
        count(&mut self.units.iter().map(|u| u.0.clone()))
            .into_iter()
            .filter(|(k, _)| kind_of(&k.1).is_some())
            .flat_map(|(k, n)| {
                let more = n
                    .saturating_sub(of(there, &k))
                    .saturating_sub(of(&begun, &k));
                std::iter::repeat_n(k, more)
            })
            .collect()
    }

    /// What is compiled when all of `begun` had to be: these, and all that needs one of them.
    fn compiled(&self, begun: &[UnitKey]) -> HashSet<usize> {
        let mut needed_by = vec![Vec::new(); self.units.len()];
        for (i, (_, deps)) in self.units.iter().enumerate() {
            for d in deps {
                if let Some(n) = needed_by.get_mut(*d) {
                    n.push(i);
                }
            }
        }
        let mut out = HashSet::new();
        let mut todo = Vec::new();
        for k in begun {
            // The same crate can be there more than once, for the program and for build scripts.
            if let Some(i) =
                (0..self.units.len()).find(|i| self.units[*i].0 == *k && !todo.contains(i))
            {
                todo.push(i);
            }
        }
        while let Some(i) = todo.pop() {
            if out.insert(i) {
                todo.extend(&needed_by[i]);
            }
        }
        out
    }
}

/// "syn" from "registry+https://…#syn@2.0.119", "app" from "path+file:///home/me/app#0.1.0".
fn package_name(id: &str) -> String {
    let (path, end) = id.split_once('#').unwrap_or((id, ""));
    match end.split_once('@') {
        Some((name, _)) => name.to_owned(),
        None => path.rsplit('/').next().unwrap_or(path).to_owned(),
    }
}

/// Something left to compile.
#[derive(Clone, Debug)]
struct Todo {
    /// In seconds, from now.
    left: f32,
    running: bool,
    needs: Vec<usize>,
    /// Programs need all of a crate, others only its first part.
    program: bool,
}

/// How long all of it takes with so many at once, each as soon as what it needs is there.
fn time_left(todo: &[Todo], at_once: usize) -> f32 {
    /// What of a crate has to be compiled before others that use it can start.
    const FIRST_PART: f32 = 0.6;
    let mut end = vec![None::<f32>; todo.len()];
    let mut begin = vec![0.0f32; todo.len()];
    let mut free = vec![0.0f32; at_once.max(1)];
    let mut last = 0.0f32;
    for (i, t) in todo.iter().enumerate().filter(|(_, t)| t.running) {
        end[i] = Some(t.left);
        last = last.max(t.left);
        if let Some(f) = free.iter_mut().min_by(|a, b| a.total_cmp(b)) {
            *f = t.left;
        }
    }
    loop {
        // The one that can start first, and of those the longest.
        let next = (0..todo.len())
            .filter(|i| end[*i].is_none())
            .filter_map(|i| {
                let mut ready = 0.0f32;
                for d in &todo[i].needs {
                    let e = end[*d]?;
                    ready = ready.max(if todo[i].program {
                        e
                    } else {
                        begin[*d] + (e - begin[*d]) * FIRST_PART
                    });
                }
                Some((i, ready))
            })
            .min_by(|a, b| {
                a.1.total_cmp(&b.1)
                    .then(todo[b.0].left.total_cmp(&todo[a.0].left))
            });
        let Some((i, ready)) = next else {
            return last;
        };
        let slot = free
            .iter_mut()
            .min_by(|a, b| a.total_cmp(b))
            .expect("there is at least one");
        begin[i] = ready.max(*slot);
        let e = begin[i] + todo[i].left;
        *slot = e;
        end[i] = Some(e);
        last = last.max(e);
    }
}

// ---------------------------------------------------------------------------
// The times before
// ---------------------------------------------------------------------------

/// How long crates and commands took, kept over restarts.
#[derive(Clone, Debug, Default, PartialEq)]
struct History {
    /// "release/ring/lib-ring" to seconds.
    crates: HashMap<String, f32>,
    /// "/home/me/app: release Build" to the last ones, newest last.
    builds: HashMap<String, Vec<f32>>,
}

impl History {
    const BUILDS: usize = 5;

    fn path() -> Option<PathBuf> {
        std::env::var_os("XDG_STATE_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
            .map(|d| d.join("shoji-bar-4/cargo-history.json"))
    }

    fn parse(raw: &str) -> Self {
        let v: serde_json::Value = serde_json::from_str(raw).unwrap_or_default();
        let map = |k: &str| v.get(k).and_then(|m| m.as_object()).cloned();
        Self {
            crates: map("crates")
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| Some((k, v.as_f64()? as f32)))
                .collect(),
            builds: map("builds")
                .into_iter()
                .flatten()
                .map(|(k, v)| {
                    let list = v.as_array().into_iter().flatten();
                    (k, list.filter_map(|v| Some(v.as_f64()? as f32)).collect())
                })
                .collect(),
        }
    }

    fn to_json(&self) -> String {
        // A tenth of a second is enough.
        let round = |v: &f32| (*v as f64 * 10.0).round() / 10.0;
        serde_json::json!({
            "crates": self.crates.iter().map(|(k, v)| (k.clone(), round(v)))
                .collect::<std::collections::BTreeMap<_, _>>(),
            "builds": self.builds.iter()
                .map(|(k, v)| (k.clone(), v.iter().map(round).collect::<Vec<_>>()))
                .collect::<std::collections::BTreeMap<_, _>>(),
        })
        .to_string()
    }

    fn load() -> Self {
        Self::path()
            .and_then(|p| fs::read_to_string(p).ok())
            .map(|raw| Self::parse(&raw))
            .unwrap_or_default()
    }

    fn save(&self) {
        let Some(path) = Self::path() else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        // Another file first, for it never to be there half.
        let new = path.with_extension("json.new");
        if fs::write(&new, self.to_json()).is_ok() {
            let _ = fs::rename(&new, &path);
        }
    }

    fn add_build(&mut self, key: &str, secs: f32) {
        let list = self.builds.entry(key.to_owned()).or_default();
        list.push(secs);
        if list.len() > Self::BUILDS {
            list.remove(0);
        }
    }

    /// The middle one of the last builds.
    fn usual(&self, key: &str) -> Option<f32> {
        let mut list = self.builds.get(key)?.clone();
        list.sort_by(f32::total_cmp);
        list.get(list.len() / 2).copied()
    }
}

fn history_key(profile: &str, (package, stem): &UnitKey) -> String {
    format!("{profile}/{package}/{stem}")
}

// ---------------------------------------------------------------------------
// Processes
// ---------------------------------------------------------------------------

fn argv_of(pid: u32) -> Vec<String> {
    fs::read(format!("/proc/{pid}/cmdline"))
        .map(|raw| {
            raw.split(|b| *b == 0)
                .filter(|a| !a.is_empty())
                .map(|a| String::from_utf8_lossy(a).into_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn exe_of(pid: u32) -> Option<PathBuf> {
    fs::read_link(format!("/proc/{pid}/exe")).ok()
}

fn is_cargo(pid: u32) -> bool {
    exe_of(pid).is_some_and(|e| {
        // An upgrade of cargo while it runs leaves " (deleted)" there.
        let e = e.to_string_lossy();
        e.trim_end_matches(" (deleted)").ends_with("/cargo")
    })
}

#[derive(Clone, Debug, Default)]
struct Stat {
    ppid: u32,
    /// Processor time, in ticks.
    ticks: u64,
    /// Since the system started, in ticks.
    started: u64,
    /// In pages.
    rss: u64,
}

fn parse_stat(raw: &str) -> Option<Stat> {
    // The name can have spaces and brackets in it.
    let f: Vec<&str> = raw[raw.rfind(')')? + 1..].split_whitespace().collect();
    let n = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok());
    Some(Stat {
        ppid: n(1)? as u32,
        ticks: n(11)? + n(12)?,
        started: n(19)?,
        rss: n(21)?,
    })
}

fn stat_of(pid: u32) -> Option<Stat> {
    parse_stat(&fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// When a process started, as the clock files are dated with.
fn started_at(stat: &Stat) -> Option<SystemTime> {
    let up: f64 = fs::read_to_string("/proc/uptime")
        .ok()?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64;
    let age = (up - stat.started as f64 / ticks).max(0.0);
    SystemTime::now().checked_sub(Duration::from_secs_f64(age))
}

/// All processes below one.
fn below(pid: u32, out: &mut Vec<u32>) {
    let Ok(tasks) = fs::read_dir(format!("/proc/{pid}/task")) else {
        return;
    };
    for task in tasks.flatten() {
        let raw = fs::read_to_string(task.path().join("children")).unwrap_or_default();
        for child in raw.split_whitespace().filter_map(|c| c.parse().ok()) {
            if !out.contains(&child) {
                out.push(child);
                below(child, out);
            }
        }
    }
}

fn stage_of(pid: u32) -> Stage {
    let names = fs::read_dir(format!("/proc/{pid}/task"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|t| fs::read_to_string(t.path().join("comm")).ok());
    let mut stage = Stage::Reading;
    for name in names {
        if name.starts_with("lto ") {
            return Stage::Joining;
        }
        if name.starts_with("opt ") || name.starts_with("codegen ") {
            stage = Stage::Optimizing;
        }
    }
    stage
}

/// The AI that started a process, from what it leaves in the environment of its commands. Only
/// these names are looked for.
fn starter_from(environ: &[u8], ancestors: &[String]) -> Option<String> {
    let mut claude = None;
    let mut codex = false;
    for var in environ.split(|b| *b == 0) {
        if var == b"CLAUDE_CODE_ENTRYPOINT=claude-desktop" {
            claude = Some("claude-desktop");
        } else if var.starts_with(b"CLAUDECODE=") {
            claude = claude.or(Some("claude-code"));
        } else if var.starts_with(b"CODEX_SANDBOX") || var.starts_with(b"CODEX_THREAD_ID=") {
            codex = true;
        }
    }
    let has = |name: &str| ancestors.iter().any(|a| a.contains(name));
    let slug = if codex || has("codex") {
        "codex"
    } else if let Some(claude) = claude {
        claude
    } else if has("antigravity") {
        "antigravity"
    } else {
        return None;
    };
    Some(slug.to_owned())
}

fn pidfd_open(pid: u32) -> RawFd {
    unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) as RawFd }
}

/// How a process that is over ended, as `wait` would tell its parent.
fn exit_status(pidfd: RawFd) -> Option<i32> {
    /// `struct pidfd_info` as of its first version.
    #[repr(C)]
    #[derive(Default)]
    struct Info {
        mask: u64,
        cgroup: u64,
        ids: [u32; 11],
        exit_code: i32,
    }
    const PIDFD_INFO_EXIT: u64 = 1 << 3;
    let mut info = Info {
        mask: PIDFD_INFO_EXIT,
        ..Default::default()
    };
    // _IOWR(0xFF, 11, struct pidfd_info)
    let request = (3u64 << 30) | ((size_of::<Info>() as u64) << 16) | (0xFF << 8) | 11;
    // It is there only once the parent has taken note of the end.
    for _ in 0..20 {
        info.mask = PIDFD_INFO_EXIT;
        let ok = unsafe { libc::ioctl(pidfd, request as _, &mut info) } == 0;
        if ok && info.mask & PIDFD_INFO_EXIT != 0 {
            return Some(info.exit_code);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

fn read_memory() -> Memory {
    let info = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let of = |name: &str| {
        info.lines()
            .find_map(|l| l.strip_prefix(name)?.split_whitespace().next())
            .and_then(|n| n.parse::<f32>().ok())
    };
    let waits = fs::read_to_string("/proc/pressure/memory")
        .ok()
        .and_then(|raw| {
            raw.lines()
                .next()?
                .split_whitespace()
                .find_map(|w| w.strip_prefix("avg10=")?.parse().ok())
        });
    Memory {
        free: match (of("MemAvailable:"), of("MemTotal:")) {
            (Some(free), Some(all)) if all > 0.0 => free / all,
            _ => 1.0,
        },
        waits: waits.unwrap_or(0.0),
    }
}

// ---------------------------------------------------------------------------
// One build
// ---------------------------------------------------------------------------

struct Watched {
    pid: u32,
    pidfd: RawFd,
    command: Command,
    cwd: PathBuf,
    root: PathBuf,
    name: String,
    starter: Option<String>,
    since: SystemTime,
    started: Instant,
    /// Folders of profiles it writes to.
    profile_dirs: Vec<PathBuf>,
    /// The times before, read before this build goes over them.
    before: HashMap<String, f32>,
    /// How many of each unit were there.
    there: HashMap<UnitKey, usize>,
    seen: HashMap<PathBuf, Seen>,
    graph: Option<Graph>,
    graph_from: Option<mpsc::Receiver<Option<Graph>>>,
    worked_since: Option<Instant>,
    linking: bool,
    testing: bool,
    ticks: HashMap<u32, u64>,
    measured: Instant,
    cores: f32,
    memory: u64,
    ratio: f32,
}

/// What is known of the rest of a build.
#[derive(Default)]
struct Outlook {
    /// How many crates are compiled in all, and how many of them are programs or tests.
    expected: usize,
    programs: usize,
    reused: usize,
    /// In seconds.
    left: Option<f32>,
}

struct Seen {
    print: Print,
    stage: Stage,
    /// The size of its messages when they were read.
    read: u64,
    warnings: u32,
    errors: Vec<Problem>,
}

impl Watched {
    fn new(pid: u32, history: &History) -> Option<Self> {
        let argv = argv_of(pid);
        let command = parse_command(&argv)?;
        let stat = stat_of(pid)?;
        let cwd = fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
        let here = match &command.manifest {
            Some(m) => cwd.join(m).parent().unwrap_or(&cwd).to_owned(),
            None => cwd.clone(),
        };
        let root = project_root(&here);
        let name = command.install.clone().unwrap_or_else(|| {
            root.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Rust".into())
        });
        let environ = fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
        let ancestors = crate::ai_activities::read_ancestor_comms(stat.ppid);
        let since = started_at(&stat)?
            // Files are dated by a clock that is a few milliseconds late.
            .checked_sub(Duration::from_millis(30))?;
        let target = command
            .target_dir
            .as_ref()
            .map_or_else(|| root.join("target"), |t| cwd.join(t));
        let profile_dir = target.join(&command.profile);
        let mut out = Self {
            pid,
            pidfd: pidfd_open(pid),
            cwd,
            root,
            name,
            starter: starter_from(&environ, &ancestors),
            since,
            started: Instant::now()
                .checked_sub(since.elapsed().unwrap_or_default())
                .unwrap_or_else(Instant::now),
            profile_dirs: Vec::new(),
            before: HashMap::new(),
            there: HashMap::new(),
            seen: HashMap::new(),
            graph: None,
            graph_from: None,
            worked_since: None,
            linking: false,
            testing: false,
            ticks: HashMap::new(),
            measured: Instant::now(),
            cores: 0.0,
            memory: 0,
            ratio: 0.0,
            command,
        };
        out.add_profile_dir(profile_dir, history);
        Some(out)
    }

    fn add_profile_dir(&mut self, dir: PathBuf, history: &History) {
        if self.profile_dirs.contains(&dir) {
            return;
        }
        // The newest time of each that was there before.
        let mut newest: HashMap<String, SystemTime> = HashMap::new();
        for p in scan(&dir) {
            let Some(took) = p.took.filter(|_| p.begun < self.since) else {
                continue;
            };
            *self.there.entry(p.key.clone()).or_default() += 1;
            let key = history_key(&profile_name(&dir), &p.key);
            if newest.get(&key).is_none_or(|t| *t < p.begun) {
                newest.insert(key.clone(), p.begun);
                self.before.insert(key, took);
            }
        }
        for (k, v) in &history.crates {
            self.before.entry(k.clone()).or_insert(*v);
        }
        self.profile_dirs.push(dir);
    }

    fn usual(&self, key: &UnitKey) -> Option<f32> {
        self.before
            .get(&history_key(&self.command.profile, key))
            .copied()
    }

    /// Which crates it compiles, asked of cargo itself with the same command.
    fn ask_for_graph(&mut self) {
        if self.graph.is_some() || self.graph_from.is_some() || self.command.what == What::Install {
            return;
        }
        let (to, from) = mpsc::channel();
        self.graph_from = Some(from);
        let (args, cwd) = (self.command.args.clone(), self.cwd.clone());
        let _ = std::thread::Builder::new()
            .name("cargo-graph".into())
            .spawn(move || {
                let out = std::process::Command::new("cargo")
                    .args(args)
                    .args(["--unit-graph", "-Zunstable-options", "--offline"])
                    // The option is not stable yet. It only prints and compiles nothing.
                    .env("RUSTC_BOOTSTRAP", "1")
                    .current_dir(cwd)
                    .stdin(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .output();
                let graph = out
                    .ok()
                    .and_then(|o| Graph::parse(&String::from_utf8_lossy(&o.stdout)));
                let _ = to.send(graph);
            });
    }

    /// Looks at all of it again.
    fn look(&mut self, history: &History) {
        let mut pids = Vec::new();
        below(self.pid, &mut pids);
        if is_calm(self.pid) {
            give_way(&pids, true);
        }
        let now = Instant::now();
        let ticks_each = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f32;
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1) as u64;
        let mut ticks = HashMap::new();
        let mut used = 0;
        let mut rss = 0;
        let mut stages: HashMap<PathBuf, Stage> = HashMap::new();
        let mut linking = false;
        let mut testing = false;
        for pid in std::iter::once(self.pid).chain(pids) {
            let Some(stat) = stat_of(pid) else {
                continue;
            };
            used += stat
                .ticks
                .saturating_sub(self.ticks.get(&pid).copied().unwrap_or(0));
            ticks.insert(pid, stat.ticks);
            rss += stat.rss * page;
            if pid == self.pid {
                continue;
            }
            let Some(exe) = exe_of(pid) else {
                continue;
            };
            let exe_name = exe.file_name().unwrap_or_default().to_string_lossy();
            match &*exe_name {
                "rustc" => {
                    let argv = argv_of(pid);
                    let Some(dir) = argv
                        .iter()
                        .position(|a| a == "--out-dir")
                        .and_then(|i| argv.get(i + 1))
                        .map(PathBuf::from)
                    else {
                        continue;
                    };
                    if let Some(p) = profile_dir_of(&dir) {
                        self.add_profile_dir(p, history);
                    }
                    if let Some(unit) = dir.parent() {
                        stages.insert(unit.join("fingerprint"), stage_of(pid));
                    }
                }
                "ld.lld" | "ld" | "ld.bfd" | "ld.gold" | "mold" | "rust-lld" | "collect2"
                | "wild" => linking = true,
                _ => {
                    testing |= self.command.what == What::Test
                        && !exe_name.starts_with("build-script")
                        && !exe_name.starts_with("build_script")
                        && self
                            .profile_dirs
                            .iter()
                            .any(|d| d.parent().is_some_and(|t| exe.starts_with(t)));
                }
            }
        }
        let passed = now.duration_since(self.measured).as_secs_f32();
        if passed > 0.2 {
            self.cores = used as f32 / ticks_each / passed;
            self.measured = now;
            self.ticks = ticks;
        }
        self.memory = rss;
        self.linking = linking;
        self.testing |= testing;

        for dir in self.profile_dirs.clone() {
            for print in scan(&dir) {
                if print.begun < self.since || kind_of(&print.key.1).is_none() {
                    continue;
                }
                let at = print.output.clone();
                let seen = self.seen.entry(at).or_insert_with(|| Seen {
                    print: print.clone(),
                    stage: Stage::Reading,
                    read: 0,
                    warnings: 0,
                    errors: Vec::new(),
                });
                if let Some(stage) = print.output.parent().and_then(|d| stages.get(d)) {
                    seen.stage = *stage;
                }
                let size = fs::metadata(&print.output).map_or(0, |m| m.len());
                if size != seen.read {
                    seen.read = size;
                    if let Ok(raw) = fs::read_to_string(&print.output) {
                        (seen.warnings, seen.errors) = read_messages(&raw);
                    }
                }
                seen.print = print;
            }
        }
        if !self.seen.is_empty() {
            self.ask_for_graph();
        }
        if self.worked_since.is_none() && (!self.seen.is_empty() || self.testing) {
            // It began before this look at it.
            let already = self
                .seen
                .values()
                .filter_map(|s| s.print.begun.elapsed().ok())
                .max()
                .unwrap_or_default();
            self.worked_since = now.checked_sub(already).or(Some(now));
        }
        if let Some(graph) = self.graph_from.as_ref().and_then(|r| r.try_recv().ok()) {
            self.graph = graph;
        }
    }

    fn worth_it(&self) -> bool {
        self.worked_since.is_some_and(|t| t.elapsed() >= WORTH_IT)
    }

    fn pieces(&self) -> Vec<Piece> {
        let mut seen: Vec<&Seen> = self.seen.values().collect();
        seen.sort_by(|a, b| (a.print.begun, &a.print.key).cmp(&(b.print.begun, &b.print.key)));
        seen.into_iter()
            .filter_map(|s| {
                let kind = kind_of(&s.print.key.1)?;
                Some(Piece {
                    name: s.print.key.0.clone(),
                    kind,
                    begun: s
                        .print
                        .begun
                        .duration_since(self.since)
                        .map_or(0.0, |d| d.as_secs_f32()),
                    took: s.print.took.unwrap_or_else(|| {
                        s.print.begun.elapsed().map_or(0.0, |d| d.as_secs_f32())
                    }),
                    usual: self.usual(&s.print.key),
                    done: s.print.took.is_some(),
                    failed: !s.errors.is_empty(),
                    warnings: s.warnings,
                    stage: s.stage,
                })
            })
            .collect()
    }

    fn outlook(&self) -> Outlook {
        let begun = self
            .seen
            .values()
            .filter(|s| kind_of(&s.print.key.1) != Some(Kind::Script))
            .count();
        let left_of = |s: &Seen| {
            let so_far = s.print.begun.elapsed().map_or(0.0, |d| d.as_secs_f32());
            self.usual(&s.print.key)
                // Longer than it ever took: a tenth more is as good a guess as any.
                .map(|u| (u - so_far).max(so_far * 0.1))
        };
        let Some(graph) = &self.graph else {
            let left = self
                .seen
                .values()
                .filter(|s| s.print.took.is_none())
                .map(left_of)
                .try_fold(0.0f32, |a, l| Some(a.max(l?)));
            return Outlook {
                expected: begun,
                left: left.filter(|_| begun > 0),
                ..Default::default()
            };
        };
        let mut keys: Vec<UnitKey> = self.seen.values().map(|s| s.print.key.clone()).collect();
        keys.extend(graph.missing(&self.there, &keys));
        let compiled = graph.compiled(&keys);
        let of = |wanted: &[Kind]| {
            compiled
                .iter()
                .filter(|i| kind_of(&graph.units[**i].0.1).is_some_and(|k| wanted.contains(&k)))
                .count()
        };
        let expected = of(&[Kind::Lib, Kind::Bin, Kind::Test]).max(begun);
        let programs = of(&[Kind::Bin, Kind::Test]);

        // Those not done yet, with their places in the list of them.
        let mut done: HashMap<&UnitKey, usize> = HashMap::new();
        let mut running: HashMap<&UnitKey, &Seen> = HashMap::new();
        for s in self.seen.values() {
            if s.print.took.is_some() {
                *done.entry(&s.print.key).or_default() += 1;
            } else {
                running.insert(&s.print.key, s);
            }
        }
        let mut order: Vec<usize> = compiled.into_iter().collect();
        order.sort_unstable();
        order.retain(|i| match done.get_mut(&graph.units[*i].0) {
            Some(n) if *n > 0 => {
                *n -= 1;
                false
            }
            _ => true,
        });
        let place: HashMap<usize, usize> = order.iter().enumerate().map(|(p, i)| (*i, p)).collect();
        let mut unknown = 0;
        let todo: Vec<Todo> = order
            .iter()
            .map(|i| {
                let (key, deps) = &graph.units[*i];
                let kind = kind_of(&key.1);
                let now = running.get(key);
                let known = match now {
                    Some(s) => left_of(s),
                    None => self.usual(key),
                };
                unknown += u32::from(known.is_none() && kind.is_some());
                Todo {
                    left: known.unwrap_or(if kind.is_some() { NEW_CRATE } else { 0.3 }),
                    running: now.is_some(),
                    needs: deps.iter().filter_map(|d| place.get(d).copied()).collect(),
                    program: matches!(kind, Some(Kind::Bin | Kind::Test)),
                }
            })
            .collect();
        let jobs = self.command.jobs.unwrap_or_else(default_jobs);
        // Half of them never seen before is too little to say something.
        let left = (unknown as usize * 2 <= todo.len()).then(|| time_left(&todo, jobs));
        Outlook {
            expected,
            programs,
            reused: graph.crates().saturating_sub(expected),
            left,
        }
    }

    fn history_key(&self) -> String {
        format!(
            "{}: {} {:?}",
            self.root.display(),
            self.command.profile,
            self.command.what
        )
    }

    fn view(&mut self, ended: Option<Phase>, history: &History) -> Build {
        let pieces = self.pieces();
        let Outlook {
            expected,
            programs,
            reused,
            left,
        } = self.outlook();
        let elapsed = self.started.elapsed();
        let phase = ended.unwrap_or(if self.testing {
            Phase::Testing
        } else if pieces.is_empty() {
            Phase::Preparing
        } else if self.linking && pieces.iter().filter(|p| !p.done).count() <= 1 {
            Phase::Linking
        } else {
            Phase::Compiling
        });
        let left = left.filter(|_| matches!(phase, Phase::Compiling | Phase::Linking));
        let ratio = match (phase, left) {
            (Phase::Done | Phase::Testing, _) => 1.0,
            (_, Some(left)) => elapsed.as_secs_f32() / (elapsed.as_secs_f32() + left).max(0.1),
            _ if expected > 0 => {
                pieces.iter().filter(|p| p.done).count() as f32 / expected.max(pieces.len()) as f32
            }
            _ => 0.0,
        };
        self.ratio = self.ratio.max(ratio.clamp(0.0, 1.0));
        let mut errors: Vec<Problem> = Vec::new();
        for p in self.seen.values().flat_map(|s| &s.errors) {
            // A test and the program itself say the same.
            if !errors.iter().any(|e| e.text == p.text) {
                errors.push(p.clone());
            }
        }
        Build {
            pid: self.pid,
            root: self.root.clone(),
            name: self.name.clone(),
            what: self.command.what,
            profile: self.command.profile.clone(),
            starter: self.starter.clone(),
            phase,
            started: self.started,
            took: ended.map(|_| elapsed),
            expected: if ended == Some(Phase::Done) {
                pieces.iter().filter(|p| p.kind != Kind::Script).count()
            } else {
                expected
            },
            programs,
            reused,
            ratio: self.ratio,
            left: left.map(Duration::from_secs_f32),
            usual: history
                .usual(&self.history_key())
                .map(Duration::from_secs_f32),
            warnings: pieces.iter().map(|p| p.warnings).sum(),
            pieces,
            errors,
            cores: self.cores,
            memory: self.memory,
            brief: false,
            outputs: if ended == Some(Phase::Done) {
                self.outputs()
            } else {
                Vec::new()
            },
            folder: self.profile_dirs.first().filter(|d| d.is_dir()).cloned(),
        }
    }

    fn outputs(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self
            .seen
            .values()
            .filter_map(|s| program_of(&s.print))
            .filter(|p| p.is_file())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Whether cargo is still at it: with `cargo run` it becomes the program it built.
    fn became_program(&self) -> bool {
        self.command.what == What::Run && exe_of(self.pid).is_some() && !is_cargo(self.pid)
    }

    fn ended_as(&self, status: Option<i32>) -> Phase {
        ended_as(
            status,
            self.testing,
            self.seen.values().any(|s| !s.errors.is_empty()),
            self.seen.values().any(|s| s.print.took.is_none()),
        )
    }

    /// Keeps how long it all took for the next time.
    fn remember(&self, history: &mut History, phase: Phase) {
        for s in self.seen.values() {
            if let Some(took) = s.print.took {
                history
                    .crates
                    .insert(history_key(&self.command.profile, &s.print.key), took);
            }
        }
        // Only those that compiled the program itself can be compared.
        let whole = self
            .seen
            .values()
            .any(|s| matches!(kind_of(&s.print.key.1), Some(Kind::Bin | Kind::Test)));
        if phase == Phase::Done && whole && !self.testing {
            history.add_build(&self.history_key(), self.started.elapsed().as_secs_f32());
        }
        history.save();
    }
}

impl std::ops::Drop for Watched {
    fn drop(&mut self) {
        if self.pidfd >= 0 {
            unsafe { libc::close(self.pidfd) };
        }
    }
}

/// `status` is what `wait` would say, if it is known.
fn ended_as(status: Option<i32>, testing: bool, errors: bool, unfinished: bool) -> Phase {
    match status {
        Some(0) => Phase::Done,
        // By Ctrl+C or the like.
        Some(s) if matches!(s & 0x7f, libc::SIGINT | libc::SIGTERM | libc::SIGHUP) => {
            Phase::Stopped
        }
        Some(s) if s >> 8 == 130 => Phase::Stopped,
        Some(_) if testing => Phase::TestsFailed,
        Some(_) => Phase::Failed,
        None if errors => Phase::Failed,
        None if unfinished => Phase::Stopped,
        None => Phase::Done,
    }
}

fn profile_name(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// How many crates cargo compiles at once if it isn't told.
fn default_jobs() -> usize {
    let set = std::env::var_os("HOME")
        .and_then(|h| fs::read_to_string(PathBuf::from(h).join(".cargo/config.toml")).ok())
        .and_then(|raw| {
            raw.lines().find_map(|l| {
                let (k, v) = l.split_once('=')?;
                (k.trim() == "jobs").then(|| v.trim().parse().ok())?
            })
        });
    set.unwrap_or_else(|| std::thread::available_parallelism().map_or(8, |n| n.get()))
}

// ---------------------------------------------------------------------------
// The thread
// ---------------------------------------------------------------------------

/// Where cargo can be started from.
fn binaries() -> Vec<PathBuf> {
    let mut out = vec![PathBuf::from("/usr/bin/cargo")];
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        out.push(home.join(".cargo/bin/cargo"));
        for t in fs::read_dir(home.join(".rustup/toolchains"))
            .into_iter()
            .flatten()
            .flatten()
        {
            out.push(t.path().join("bin/cargo"));
        }
    }
    out.retain(|p| p.is_file());
    out
}

/// The cargos that run now and are not looked at yet.
fn new_cargos(known: &HashSet<u32>) -> Vec<u32> {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| !known.contains(pid))
        .filter(|pid| {
            fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|c| c.trim() == "cargo")
        })
        .collect()
}

fn poll(fds: &mut [libc::pollfd], wait: Option<Duration>) -> bool {
    let ms = wait.map_or(-1, |w| w.as_millis() as i32);
    unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) >= 0 }
}

/// Starts to look out for builds. `tell` gets all that run now, and each that ends once more.
pub fn install(tell: impl Fn(Update) + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("cargo-watch".into())
        .spawn(move || watch(&tell));
}

fn watch(tell: &dyn Fn(Update)) {
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    if fd < 0 {
        return;
    }
    let mask = libc::IN_OPEN | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_ATTRIB;
    // Before the first watch, for a build that starts in between not to be missed.
    let add_all = || {
        for path in binaries() {
            add_watch(fd, &path, mask);
        }
        // Where a new cargo comes from an upgrade.
        add_watch(fd, Path::new("/usr/bin"), libc::IN_MOVED_TO);
    };
    add_all();
    let mut history = History::load();
    let mut builds: Vec<Watched> = Vec::new();
    // Cargos that don't build something to show, for as long as they run.
    let mut others: HashSet<u32> = HashSet::new();
    let mut told = false;
    // A build may be on already.
    let mut look_for_new = true;
    let mut buf = [0u8; 4096];
    loop {
        if !ENABLED.load(Ordering::Relaxed) {
            builds.clear();
            look_for_new = false;
        }
        if look_for_new {
            others.retain(|p| Path::new(&format!("/proc/{p}")).exists());
            let known: HashSet<u32> = builds
                .iter()
                .map(|b| b.pid)
                .chain(others.iter().copied())
                .collect();
            for pid in new_cargos(&known) {
                // One that a build started is a part of that build.
                let mut inside = false;
                let mut up = stat_of(pid).map_or(0, |s| s.ppid);
                while up > 1 && !inside {
                    inside = builds.iter().any(|b| b.pid == up) || up == std::process::id();
                    up = stat_of(up).map_or(0, |s| s.ppid);
                }
                match (!inside).then(|| Watched::new(pid, &history)).flatten() {
                    Some(w) => builds.push(w),
                    None => {
                        others.insert(pid);
                    }
                }
            }
        }
        look_for_new = false;

        let mut fds = vec![libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        }];
        fds.extend(builds.iter().map(|b| libc::pollfd {
            fd: b.pidfd,
            events: libc::POLLIN,
            revents: 0,
        }));
        // Asleep for as long as nothing builds.
        if !poll(&mut fds, (!builds.is_empty()).then_some(EACH))
            && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted
        {
            break;
        }
        if fds[0].revents & libc::POLLIN != 0 {
            let mut lost = false;
            loop {
                let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
                if n <= 0 {
                    break;
                }
                for (_, name) in parse_inotify_events(&buf[..n as usize]) {
                    // Without a name it is about a binary itself.
                    look_for_new |= name.is_empty();
                    lost |= name.is_empty() || name == "cargo";
                }
            }
            if lost {
                // Watches of what is there already are only set again.
                add_all();
            }
            if look_for_new {
                // The new process has to become cargo first.
                std::thread::sleep(Duration::from_millis(15));
            }
        }

        let mut out = Vec::new();
        let ends: Vec<bool> = fds[1..]
            .iter()
            .map(|f| f.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0)
            .collect();
        let mut i = 0;
        builds.retain_mut(|b| {
            let ended = ends.get(i).copied().unwrap_or(false)
                || (b.pidfd < 0 && !Path::new(&format!("/proc/{}", b.pid)).exists());
            i += 1;
            b.look(&history);
            let phase = if ended {
                Some(b.ended_as(exit_status(b.pidfd)))
            } else {
                b.became_program().then_some(Phase::Done)
            };
            let Some(phase) = phase else {
                if b.worth_it() {
                    out.push(b.view(None, &history));
                }
                return true;
            };
            let mut view = b.view(Some(phase), &history);
            view.brief = !(b.worth_it() || (phase == Phase::Failed && !view.errors.is_empty()));
            out.push(view);
            if !b.seen.is_empty() {
                b.remember(&mut history, phase);
            }
            if let Ok(mut calm) = CALM.lock()
                && let Some(i) = calm.iter().position(|p| *p == b.pid)
            {
                calm.remove(i);
                // The program it has become is to run as any other.
                give_way(&[b.pid], false);
            }
            // The program `cargo run` has become is not cargo any more.
            others.insert(b.pid);
            false
        });
        if !out.is_empty() || std::mem::take(&mut told) {
            told = !out.is_empty();
            tell(Update {
                builds: out,
                memory: read_memory(),
            });
        }
    }
    unsafe { libc::close(fd) };
}

// ---------------------------------------------------------------------------
// What can be done to a build
// ---------------------------------------------------------------------------

static ENABLED: AtomicBool = AtomicBool::new(true);

/// Whether builds are followed at all.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Ends a build as Ctrl+C does.
pub fn stop(pid: u32) {
    if !is_cargo(pid) {
        return;
    }
    let mut all = Vec::new();
    below(pid, &mut all);
    all.push(pid);
    for p in all {
        unsafe { libc::kill(p as libc::pid_t, libc::SIGINT) };
    }
}

/// Builds that leave some cores to everything else.
static CALM: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Has a build leave some cores to everything else, or not any more.
pub fn set_calm(pid: u32, calm: bool) {
    if !is_cargo(pid) {
        return;
    }
    if let Ok(mut list) = CALM.lock() {
        list.retain(|p| *p != pid);
        if calm {
            list.push(pid);
        }
    }
    let mut all = vec![pid];
    below(pid, &mut all);
    give_way(&all, calm);
}

pub fn is_calm(pid: u32) -> bool {
    CALM.lock().is_ok_and(|l| l.contains(&pid))
}

/// Keeps these processes off some of the cores, or lets them use all again. What they start later
/// does as they do.
///
/// Measured here with a build of everything: other programs then draw as fast as with nothing
/// going on, instead of a quarter slower, and the build takes a tenth longer. A lower priority
/// hardly changed that, as it is the cores they share that make them slow.
fn give_way(pids: &[u32], calm: bool) {
    let all = own_cpus();
    let wanted = if calm { most_cpus(&core_of, &all) } else { all };
    let set = cpu_set(&wanted);
    for pid in pids {
        for task in fs::read_dir(format!("/proc/{pid}/task"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let Some(tid) = task.file_name().to_str().and_then(|t| t.parse().ok()) else {
                continue;
            };
            if cpus_of(tid) != wanted {
                unsafe { libc::sched_setaffinity(tid, size_of::<libc::cpu_set_t>(), &set) };
            }
        }
    }
}

fn cpu_set(cpus: &[usize]) -> libc::cpu_set_t {
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    for c in cpus {
        unsafe { libc::CPU_SET(*c, &mut set) };
    }
    set
}

/// The processors a thread may use, or 0 for this one.
fn cpus_of(tid: libc::pid_t) -> Vec<usize> {
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    if unsafe { libc::sched_getaffinity(tid, size_of::<libc::cpu_set_t>(), &mut set) } != 0 {
        return Vec::new();
    }
    (0..libc::CPU_SETSIZE as usize)
        .filter(|c| unsafe { libc::CPU_ISSET(*c, &set) })
        .collect()
}

fn own_cpus() -> Vec<usize> {
    cpus_of(0)
}

/// The core a processor is on: most have two.
fn core_of(cpu: usize) -> usize {
    let of = |what: &str| {
        fs::read_to_string(format!("/sys/devices/system/cpu/cpu{cpu}/topology/{what}"))
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
    };
    match of("core_id") {
        Some(core) => of("physical_package_id").unwrap_or(0) * 4096 + core,
        None => cpu,
    }
}

/// The processors of three quarters of the cores.
fn most_cpus(core_of: &dyn Fn(usize) -> usize, all: &[usize]) -> Vec<usize> {
    let mut cores: Vec<usize> = all.iter().map(|c| core_of(*c)).collect();
    cores.sort_unstable();
    cores.dedup();
    let keep = (cores.len() * 3 / 4).max(1);
    all.iter()
        .copied()
        .filter(|c| cores[..keep].contains(&core_of(*c)))
        .collect()
}

/// A build to look at in the preview and to test with: 12 crates and a program, of which `done`
/// are there.
pub fn demo_build(phase: Phase, done: usize) -> Build {
    const CRATES: [(&str, f32); 12] = [
        ("anti-webui-style", 2.1),
        ("cosmic-text", 6.4),
        ("smithay-client-toolkit", 5.2),
        ("taffy", 3.9),
        ("wayland-protocols", 4.4),
        ("zbus", 7.7),
        ("resvg", 3.1),
        ("naga", 14.0),
        ("wgpu", 11.0),
        ("usvg", 4.8),
        ("anti-webui-wgpu", 6.0),
        ("anti-webui", 5.0),
    ];
    let mut pieces: Vec<Piece> = CRATES
        .iter()
        .enumerate()
        .take(if done < 12 { (done + 4).min(12) } else { 12 })
        .map(|(i, (name, usual))| Piece {
            name: (*name).into(),
            kind: Kind::Lib,
            begun: i as f32 * 0.8,
            took: if i < done {
                *usual
            } else {
                [12.0, 8.0, 3.0, 2.0][i - done]
            },
            usual: Some(*usual),
            done: i < done,
            failed: false,
            warnings: if i == 2 { 2 } else { 0 },
            stage: Stage::Optimizing,
        })
        .collect();
    if done >= 12 {
        pieces.push(Piece {
            name: "shoji-bar-4".into(),
            kind: Kind::Bin,
            begun: 16.0,
            took: if done > 12 { 48.0 } else { 31.0 },
            usual: Some(48.0),
            done: done > 12,
            failed: phase == Phase::Failed,
            warnings: 0,
            stage: Stage::Joining,
        });
    }
    let error = |message: &str, place: &str| Problem {
        message: message.into(),
        place: Some(place.into()),
        text: format!("error: {message}\n --> {place}"),
    };
    Build {
        pid: 1,
        root: "/home/me/shoji-bar-4".into(),
        name: "shoji-bar-4".into(),
        what: What::Build,
        profile: "release".into(),
        starter: Some("claude-code".into()),
        phase,
        started: Instant::now(),
        took: phase.ended().then_some(Duration::from_secs(72)),
        expected: 13,
        programs: 1,
        reused: 372,
        ratio: if done >= 12 { 0.7 } else { 0.35 },
        left: (!phase.ended()).then_some(Duration::from_secs(if done >= 12 { 18 } else { 43 })),
        usual: Some(Duration::from_secs(75)),
        warnings: 2,
        errors: if phase == Phase::Failed {
            vec![
                error("cannot find value `lamp` in this scope", "src/aura.rs:214"),
                error("mismatched types", "src/liquid.rs:88"),
            ]
        } else {
            Vec::new()
        },
        cores: 10.8,
        memory: 3 << 30,
        pieces,
        brief: false,
        outputs: if phase == Phase::Done {
            vec!["/home/me/shoji-bar-4/target/release/hello".into()]
        } else {
            Vec::new()
        },
        folder: Some("/home/me/shoji-bar-4/target/release".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_where_cargo_puts_it() {
        for units in [".fingerprint/bar-1f", "build/bar/1f/fingerprint"] {
            let of = |stem: &str| {
                program_of(&Print {
                    key: ("bar".into(), stem.into()),
                    begun: SystemTime::now(),
                    took: None,
                    output: format!("/p/target/release/{units}/output-{stem}").into(),
                })
            };
            assert_eq!(of("bin-my-bar"), Some("/p/target/release/my-bar".into()));
            assert_eq!(of("example-e"), Some("/p/target/release/examples/e".into()));
            assert_eq!(of("lib-bar"), None);
            assert_eq!(of("test-bin-my-bar"), None);
        }
    }

    fn command(line: &str) -> Option<Command> {
        parse_command(&line.split(' ').map(str::to_owned).collect::<Vec<_>>())
    }

    #[test]
    fn tells_builds_from_other_commands() {
        let of = |l| command(l).map(|c| (c.what, c.profile));
        assert_eq!(of("cargo build"), Some((What::Build, "debug".into())));
        assert_eq!(of("cargo b -r"), Some((What::Build, "release".into())));
        assert_eq!(
            of("/usr/bin/cargo +nightly --color always run --bin x -- build"),
            Some((What::Run, "debug".into()))
        );
        assert_eq!(
            of("cargo t --profile=fast name"),
            Some((What::Test, "fast".into()))
        );
        assert_eq!(of("cargo bench"), Some((What::Bench, "release".into())));
        for other in [
            "cargo",
            "cargo check",
            "cargo clippy",
            "cargo doc --release",
            "cargo fmt",
            "cargo metadata",
            "cargo -p build tree",
            "cargo build --unit-graph -Zunstable-options",
        ] {
            assert_eq!(of(other), None, "{other}");
        }
    }

    #[test]
    fn reads_where_and_what_of_a_command() {
        let c = command("cargo install --root /x ripgrep@14 -j 4").unwrap();
        assert_eq!(
            (c.what, c.install.as_deref()),
            (What::Install, Some("ripgrep"))
        );
        assert_eq!((c.profile.as_str(), c.jobs), ("release", Some(4)));
        let c = command("cargo build --manifest-path a/Cargo.toml --target-dir=/t -- z").unwrap();
        assert_eq!(c.manifest, Some("a/Cargo.toml".into()));
        assert_eq!(c.target_dir, Some("/t".into()));
        assert_eq!(c.args.last().unwrap(), "--target-dir=/t");
    }

    #[test]
    fn knows_the_folder_a_crate_is_compiled_to() {
        for (out, profile) in [
            ("/a/target/release/build/ring/12/out", "/a/target/release"),
            ("/a/target/debug/deps", "/a/target/debug"),
            ("/a/target/debug/build/ring-12", "/a/target/debug"),
            // With `--target`.
            ("/a/target/x86/release/deps", "/a/target/x86/release"),
        ] {
            assert_eq!(
                profile_dir_of(Path::new(out)),
                Some(profile.into()),
                "{out}"
            );
        }
        assert_eq!(profile_dir_of(Path::new("/tmp/out")), None);
    }

    #[test]
    fn sorts_units() {
        assert_eq!(kind_of("lib-ring"), Some(Kind::Lib));
        assert_eq!(kind_of("bin-app"), Some(Kind::Bin));
        assert_eq!(kind_of("test-bin-app"), Some(Kind::Test));
        assert_eq!(kind_of("test-integration-test-x"), Some(Kind::Test));
        assert_eq!(
            kind_of("build-script-build-script-build"),
            Some(Kind::Script)
        );
        assert_eq!(kind_of("run-build-script-build-script-build"), None);
    }

    #[test]
    fn takes_warnings_and_errors_from_messages() {
        let raw = r#"{"$message_type":"artifact","artifact":"/x"}
{"$message_type":"diagnostic","level":"warning","message":"unused variable: `a`","spans":[],"rendered":"w"}
{"$message_type":"diagnostic","level":"warning","message":"1 warning emitted","spans":[],"rendered":"w"}
{"$message_type":"diagnostic","level":"error","message":"mismatched types\nmore","spans":[{"file_name":"src/a.rs","line_start":1,"is_primary":false},{"file_name":"src/b.rs","line_start":7,"is_primary":true}],"rendered":"\u001b[1m\u001b[91merror\u001b[0m: mismatched\n"}
{"$message_type":"diagnostic","level":"error","message":"aborting due to 1 previous error","spans":[],"rendered":"x"}
not json"#;
        let (warnings, errors) = read_messages(raw);
        assert_eq!(warnings, 1);
        assert_eq!(
            errors,
            [Problem {
                message: "mismatched types".into(),
                place: Some("src/b.rs:7".into()),
                text: "error: mismatched".into(),
            }]
        );
    }

    /// app needs b and c, both need a; d is by itself.
    fn graph() -> Graph {
        let unit = |name: &str, kind: &str, deps: &[usize]| {
            serde_json::json!({
                "pkg_id": format!("registry+https://x/index#{name}@1.0.0"),
                "mode": "build",
                "target": { "name": name, "kind": [kind] },
                "dependencies": deps.iter()
                    .map(|i| serde_json::json!({ "index": i })).collect::<Vec<_>>(),
            })
        };
        let raw = serde_json::json!({ "units": [
            unit("app", "bin", &[1, 2, 4]),
            unit("b", "lib", &[3]),
            unit("c", "lib", &[3]),
            unit("a", "lib", &[]),
            unit("d", "lib", &[]),
        ]});
        Graph::parse(&raw.to_string()).unwrap()
    }

    #[test]
    fn knows_what_has_to_follow() {
        let g = graph();
        assert_eq!(g.crates(), 5);
        let key = |n: &str| (n.to_owned(), format!("lib-{n}"));
        let of = |k: &[UnitKey]| {
            let mut v: Vec<_> = g.compiled(k).into_iter().collect();
            v.sort_unstable();
            v
        };
        assert_eq!(of(&[key("a")]), [0, 1, 2, 3]);
        assert_eq!(of(&[key("c")]), [0, 2]);
        assert_eq!(of(&[("app".into(), "bin-app".into())]), [0]);
        assert_eq!(of(&[key("other")]), [0usize; 0]);
        // Only d was never compiled, and a is known to be compiled now.
        let there = [("app", "bin-app"), ("b", "lib-b"), ("c", "lib-c")]
            .map(|(n, s)| ((n.to_owned(), s.to_owned()), 1))
            .into();
        assert_eq!(g.missing(&there, &[key("a")]), [key("d")]);
    }

    #[test]
    fn names_packages() {
        assert_eq!(package_name("registry+https://x/index#syn@2.0.1"), "syn");
        assert_eq!(package_name("path+file:///home/me/app#0.1.0"), "app");
        assert_eq!(package_name("path+file:///home/me/dir#app@0.1.0"), "app");
    }

    #[test]
    fn adds_up_the_time_left() {
        let todo = |left, running, needs: &[usize], program| Todo {
            left,
            running,
            needs: needs.to_vec(),
            program,
        };
        // Two at once, then the program that needs both.
        let two = [
            todo(4.0, true, &[], false),
            todo(2.0, false, &[], false),
            todo(10.0, false, &[0, 1], true),
        ];
        assert_eq!(time_left(&two, 2), 14.0);
        assert_eq!(time_left(&two, 1), 16.0);
        // One crate only waits for the first part of another.
        let chain = [todo(10.0, true, &[], false), todo(1.0, false, &[0], false)];
        assert_eq!(time_left(&chain, 2), 10.0);
        assert_eq!(time_left(&[], 4), 0.0);
        // Going round in a circle must not go on for ever.
        assert_eq!(time_left(&[todo(1.0, false, &[0], false)], 2), 0.0);
    }

    #[test]
    fn keeps_the_times_before() {
        let mut h = History::default();
        h.crates.insert("release/a/lib-a".into(), 1.25);
        for s in [9.0, 70.0, 71.0, 90.0, 72.0, 73.0] {
            h.add_build("x", s);
        }
        assert_eq!(h.usual("x"), Some(72.0));
        assert_eq!(h.usual("y"), None);
        let back = History::parse(&h.to_json());
        assert_eq!(back.builds, h.builds);
        assert!((back.crates["release/a/lib-a"] - 1.25).abs() < 0.06);
        assert_eq!(History::parse("broken"), History::default());
    }

    #[test]
    fn reads_a_process() {
        let raw = "12 (a b) c) S 7 1 1 0 -1 0 0 0 0 0 30 12 0 0 20 0 1 0 4242 999 55 0";
        let s = parse_stat(raw).unwrap();
        assert_eq!((s.ppid, s.ticks, s.started, s.rss), (7, 42, 4242, 55));
        let own = stat_of(std::process::id()).unwrap();
        assert!(own.rss > 0 && started_at(&own).unwrap() <= SystemTime::now());
    }

    #[test]
    fn knows_which_ai_started_it() {
        let env = |s: &str| s.replace(' ', "\0").into_bytes();
        let of = |e: &str, a: &[&str]| {
            starter_from(
                &env(e),
                &a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
            )
        };
        assert_eq!(of("HOME=/x", &["fish", "kitty"]), None);
        assert_eq!(
            of("A=1 CLAUDECODE=1", &["zsh"]).as_deref(),
            Some("claude-code")
        );
        assert_eq!(
            of("CLAUDECODE=1 CLAUDE_CODE_ENTRYPOINT=claude-desktop", &[]).as_deref(),
            Some("claude-desktop")
        );
        assert_eq!(of("A=1", &["bash", "codex"]).as_deref(), Some("codex"));
        assert_eq!(of("A=1", &["antigravity"]).as_deref(), Some("antigravity"));
    }

    #[test]
    fn tells_how_it_ended() {
        let of = |s| ended_as(s, false, false, false);
        assert_eq!(of(Some(0)), Phase::Done);
        assert_eq!(of(Some(101 << 8)), Phase::Failed);
        assert_eq!(of(Some(libc::SIGINT)), Phase::Stopped);
        assert_eq!(of(Some(130 << 8)), Phase::Stopped);
        assert_eq!(
            ended_as(Some(101 << 8), true, false, false),
            Phase::TestsFailed
        );
        assert_eq!(ended_as(None, false, true, false), Phase::Failed);
        assert_eq!(ended_as(None, false, false, true), Phase::Stopped);
    }

    #[test]
    fn gets_the_exit_code_of_a_process() {
        let mut child = std::process::Command::new("sh")
            .args(["-c", "exit 7"])
            .spawn()
            .unwrap();
        let fd = pidfd_open(child.id());
        assert!(fd >= 0);
        child.wait().unwrap();
        assert_eq!(exit_status(fd), Some(7 << 8));
        unsafe { libc::close(fd) };
    }

    #[test]
    fn leaves_a_quarter_of_the_cores() {
        let all: Vec<usize> = (0..16).collect();
        // Eight cores with two each, as in this laptop.
        assert_eq!(
            most_cpus(&|c| c % 8, &all),
            [0, 1, 2, 3, 4, 5, 8, 9, 10, 11, 12, 13]
        );
        assert_eq!(most_cpus(&|c| c, &[0, 1]), [0]);
        assert_eq!(most_cpus(&|c| c, &[3]), [3]);
    }

    #[test]
    fn keeps_processes_off_some_cores_and_back() {
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let cpus = || cpus_of(child.id() as i32);
        give_way(&[child.id()], true);
        assert_eq!(cpus(), most_cpus(&core_of, &own_cpus()));
        give_way(&[child.id()], false);
        assert_eq!(cpus(), own_cpus());
        child.kill().unwrap();
        child.wait().unwrap();
    }

    /// Not a test: says for a while what it sees, for trying it with real builds.
    #[test]
    #[ignore]
    fn watch_for_a_while() {
        let secs = std::env::var("SECS").ok().and_then(|s| s.parse().ok());
        install(|u| {
            for b in &u.builds {
                if std::env::var_os("CALM").is_some() && !is_calm(b.pid) {
                    set_calm(b.pid, true);
                }
                let now: Vec<_> = b
                    .pieces
                    .iter()
                    .filter(|p| !p.done)
                    .map(|p| format!("{} {:.0}s/{:?} {:?}", p.name, p.took, p.usual, p.stage))
                    .collect();
                println!(
                    "{:.1}s {} {:?} {} {:?} by {:?} | {}/{} reused {} | {:.0}% left {:?} usual {:?} | {:.1} cores {} MB | w{} e{:?} | {:?} | {:?}",
                    b.started.elapsed().as_secs_f32(),
                    b.name,
                    b.what,
                    b.profile,
                    b.phase,
                    b.starter,
                    b.finished(),
                    b.expected,
                    b.reused,
                    b.ratio * 100.0,
                    b.left,
                    b.usual,
                    b.cores,
                    b.memory >> 20,
                    b.warnings,
                    b.errors
                        .iter()
                        .map(|e| (&e.message, &e.place))
                        .collect::<Vec<_>>(),
                    now,
                    u.memory,
                );
            }
            if u.builds.is_empty() {
                println!("nothing");
            }
        });
        std::thread::sleep(Duration::from_secs(secs.unwrap_or(30)));
    }
}
