//! What the NVIDIA card is doing and for whom, asked of NVIDIA's own library (NVML).
//!
//! Asking keeps the card awake, so it is only done while someone looks at its island, and not for
//! long if no program uses the card: then it is left alone and can go to sleep under their eyes.

use crate::gpu;
use anti_webui::prelude::*;
use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How often it is asked.
const EVERY: Duration = Duration::from_secs(1);
/// How long it is asked without anyone using the card, and then left alone.
const PATIENCE: Duration = Duration::from_secs(10);
const REST: Duration = Duration::from_secs(20);

/// Why the card is slower than it could be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slowed {
    Heat,
    Power,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbers {
    /// 0 to 1.
    pub load: f32,
    /// In bytes.
    pub used: u64,
    pub total: u64,
    /// In watts.
    pub power: Option<f32>,
    /// In °C.
    pub heat: Option<u32>,
    /// In MHz.
    pub clock: Option<u32>,
    pub slowed: Option<Slowed>,
}

/// A program that uses the card, which is often several processes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    /// The name of what runs, in lower case: "blender".
    pub key: String,
    pub name: String,
    /// Of a game that Steam runs.
    pub steam: Option<String>,
    pub pids: Vec<u32>,
    /// In bytes.
    pub memory: u64,
    /// 0 to 1.
    pub load: f32,
    /// The desktop itself, which nobody wants to quit here.
    pub system: bool,
}

impl Program {
    /// Whether that is the `app_id` of its windows.
    pub fn is_app(&self, app_id: &str) -> bool {
        let id = app_id.to_lowercase();
        let id = id.trim_end_matches(".exe");
        id == self.key
            || id.rsplit('.').next() == Some(&self.key)
            || self
                .steam
                .as_ref()
                .is_some_and(|s| id.strip_prefix("steam_app_") == Some(s))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// `None` while it is left alone, or without NVIDIA's library.
    pub numbers: Option<Numbers>,
    /// The one with the most memory first.
    pub programs: Vec<Program>,
}

/// Tells `f` once a second until the owner this is made in is gone.
pub fn watch(f: impl Fn(Reading) + 'static) {
    let to_ui = ui_channel(f);
    let (stop, stopped) = mpsc::channel::<()>();
    on_cleanup(move || drop(stop));
    std::thread::spawn(move || {
        let mut watcher = Watcher::default();
        loop {
            to_ui.send(watcher.look(Instant::now()));
            if stopped.recv_timeout(EVERY) != Err(RecvTimeoutError::Timeout) {
                return;
            }
        }
    });
}

#[derive(Default)]
struct Watcher {
    nvml: Option<Nvml>,
    /// There is no such library, or it doesn't work.
    without: bool,
    used_at: Option<Instant>,
    rests_until: Option<Instant>,
}

impl Watcher {
    fn look(&mut self, now: Instant) -> Reading {
        if !gpu::is_awake() {
            *self = Self {
                without: self.without,
                ..Self::default()
            };
            return Reading::default();
        }
        let idle = gpu::idle_holders();
        let holders = gpu::holders();
        let mut programs: HashMap<String, Program> = HashMap::new();
        let mut add = |pid: u32, memory: u64, load: f32| {
            let Some(who) = identify(pid) else { return };
            let p = programs.entry(who.key.clone()).or_insert(who);
            if !p.pids.contains(&pid) {
                p.pids.push(pid);
            }
            p.memory += memory;
            p.load = (p.load + load).min(1.0);
        };
        for pid in &holders {
            if !idle.contains(pid) {
                add(*pid, 0, 0.0);
            }
        }

        if self.rests_until.is_some_and(|t| now < t) {
            return sorted(None, programs);
        }
        self.rests_until = None;
        if self.nvml.is_none() && !self.without {
            self.nvml = Nvml::open();
            self.without = self.nvml.is_none();
        }
        let Some(nvml) = &mut self.nvml else {
            return sorted(None, programs);
        };
        let numbers = nvml.numbers();
        let loads = nvml.loads();
        for (pid, memory) in nvml.memory_by_process() {
            let load = loads.get(&pid).copied().unwrap_or(0.0);
            // What had it open while it slept isn't what woke it, until it works.
            if load > 0.0 || !idle.contains(&pid) {
                add(pid, memory, load);
            }
        }
        let used = !programs.is_empty() || numbers.is_some_and(|n| n.load > 0.0);
        let since = *self.used_at.get_or_insert(now);
        if used {
            self.used_at = Some(now);
        } else if now - since > PATIENCE {
            self.nvml = None;
            self.used_at = None;
            self.rests_until = Some(now + REST);
            return Reading::default();
        }
        sorted(numbers, programs)
    }
}

fn sorted(numbers: Option<Numbers>, programs: HashMap<String, Program>) -> Reading {
    let mut programs: Vec<Program> = programs.into_values().collect();
    programs.sort_by(|a, b| b.memory.cmp(&a.memory).then_with(|| a.key.cmp(&b.key)));
    Reading { numbers, programs }
}

/// What a process is, without what it uses.
fn identify(pid: u32) -> Option<Program> {
    let proc = Path::new("/proc").join(pid.to_string());
    let comm = std::fs::read_to_string(proc.join("comm")).ok()?;
    let exe = std::fs::read_link(proc.join("exe")).ok();
    let exe = exe
        .as_deref()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned());
    let name = name_of(exe.as_deref(), comm.trim());
    let steam = std::fs::read(proc.join("environ")).ok().and_then(|e| {
        e.split(|b| *b == 0)
            .find_map(|v| v.strip_prefix(b"SteamAppId="))
            .map(|id| String::from_utf8_lossy(id).into_owned())
            .filter(|id| id != "0" && !id.is_empty())
    });
    let key = name.to_lowercase();
    Some(Program {
        system: SYSTEM.contains(&key.as_str()) || std::os::unix::process::parent_id() == pid,
        key,
        name,
        steam,
        ..Program::default()
    })
}

const SYSTEM: &[&str] = &[
    "shoji_wm",
    "shoji-bar-4",
    "xwayland",
    "xwayland-satellite",
    "kwin_wayland",
    "gnome-shell",
    "hyprland",
    "sway",
    "niri",
    "xdg-desktop-portal",
];

/// The program's name, which for a Windows one isn't that of what runs it.
fn name_of(exe: Option<&str>, comm: &str) -> String {
    let exe = exe.map(|e| e.trim_end_matches(" (deleted)"));
    match exe {
        Some(e) if !e.starts_with("wine") => e.to_owned(),
        _ => comm
            .strip_suffix(".exe")
            .or_else(|| comm.strip_suffix(".EXE"))
            .unwrap_or(comm)
            .to_owned(),
    }
}

/// Asks a program without windows to end, as a terminal's Ctrl+C would. It can still save what it
/// has.
pub fn end(program: &Program) {
    for pid in &program.pids {
        let mut pid = *pid;
        // Only helpers may have the card open. What started them is the program.
        while let Some(parent) = parent_of(pid)
            && identify(parent).is_some_and(|p| p.key == program.key)
        {
            pid = parent;
        }
        // The number may be another's by now.
        if pid > 1 && identify(pid).is_some_and(|p| p.key == program.key && !p.system) {
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        }
    }
}

fn parent_of(pid: u32) -> Option<u32> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status
        .lines()
        .find_map(|l| l.strip_prefix("PPid:"))?
        .trim()
        .parse()
        .ok()
        .filter(|p| *p > 1)
}

// NVIDIA's library. The types are those of `nvml.h`.

type Device = *mut c_void;
type Return = c_int;
const SUCCESS: Return = 0;
const TOO_SMALL: Return = 7;
const TEMPERATURE_GPU: c_uint = 0;
const CLOCK_GRAPHICS: c_uint = 0;

const SW_POWER_CAP: u64 = 0x04;
const HW_SLOWDOWN: u64 = 0x08;
const SW_THERMAL: u64 = 0x20;
const HW_THERMAL: u64 = 0x40;
const POWER_BRAKE: u64 = 0x80;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Utilization {
    gpu: c_uint,
    memory: c_uint,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}

/// `nvmlMemory_v2_t`, which doesn't count what the driver keeps for itself as used.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Memory2 {
    version: c_uint,
    total: u64,
    reserved: u64,
    free: u64,
    used: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessInfo {
    pid: c_uint,
    used: u64,
    gpu_instance: c_uint,
    compute_instance: c_uint,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessSample {
    pid: c_uint,
    at: u64,
    sm: c_uint,
    memory: c_uint,
    encoder: c_uint,
    decoder: c_uint,
}

struct Nvml {
    lib: *mut c_void,
    device: Device,
    /// The time of the last sample that was read.
    sampled: u64,
}

impl Nvml {
    /// `None` without the library or a card it knows.
    fn open() -> Option<Self> {
        let lib = unsafe {
            libc::dlopen(
                c"libnvidia-ml.so.1".as_ptr(),
                libc::RTLD_LAZY | libc::RTLD_LOCAL,
            )
        };
        if lib.is_null() {
            return None;
        }
        let mut nvml = Self {
            lib,
            device: std::ptr::null_mut(),
            sampled: 0,
        };
        // Closed when it is dropped, also if this goes wrong.
        unsafe {
            let init: extern "C" fn() -> Return = nvml.get(c"nvmlInit_v2")?;
            let device: extern "C" fn(c_uint, *mut Device) -> Return =
                nvml.get(c"nvmlDeviceGetHandleByIndex_v2")?;
            (init() == SUCCESS && device(0, &mut nvml.device) == SUCCESS).then_some(nvml)
        }
    }

    /// # Safety
    /// `F` must be the type of the function with that name.
    unsafe fn get<F: Copy>(&self, name: &CStr) -> Option<F> {
        assert_eq!(size_of::<F>(), size_of::<*mut c_void>());
        let f = unsafe { libc::dlsym(self.lib, name.as_ptr() as *const c_char) };
        (!f.is_null()).then(|| unsafe { std::mem::transmute_copy(&f) })
    }

    fn number<T: Copy + Default>(&self, name: &CStr) -> Option<T> {
        let mut out = T::default();
        let f: extern "C" fn(Device, *mut T) -> Return = unsafe { self.get(name)? };
        (f(self.device, &mut out) == SUCCESS).then_some(out)
    }

    /// The same with something to choose before the result.
    fn number_of(&self, name: &CStr, which: c_uint) -> Option<c_uint> {
        let mut out = 0;
        let f: extern "C" fn(Device, c_uint, *mut c_uint) -> Return = unsafe { self.get(name)? };
        (f(self.device, which, &mut out) == SUCCESS).then_some(out)
    }

    fn memory(&self) -> Option<(u64, u64)> {
        let f: Option<extern "C" fn(Device, *mut Memory2) -> Return> =
            unsafe { self.get(c"nvmlDeviceGetMemoryInfo_v2") };
        let mut two = Memory2 {
            version: size_of::<Memory2>() as c_uint | (2 << 24),
            ..Memory2::default()
        };
        if f.is_some_and(|f| f(self.device, &mut two) == SUCCESS) {
            return Some((two.used, two.total));
        }
        self.number::<Memory>(c"nvmlDeviceGetMemoryInfo")
            .map(|m| (m.used, m.total))
    }

    fn numbers(&self) -> Option<Numbers> {
        let load = self
            .number::<Utilization>(c"nvmlDeviceGetUtilizationRates")?
            .gpu as f32
            / 100.0;
        let (used, total) = self.memory()?;
        let reasons = self
            .number::<u64>(c"nvmlDeviceGetCurrentClocksEventReasons")
            .or_else(|| self.number(c"nvmlDeviceGetCurrentClocksThrottleReasons"))
            .unwrap_or(0);
        Some(Numbers {
            load,
            used,
            total,
            power: self
                .number::<c_uint>(c"nvmlDeviceGetPowerUsage")
                .map(|mw| mw as f32 / 1000.0),
            heat: self.number_of(c"nvmlDeviceGetTemperature", TEMPERATURE_GPU),
            clock: self.number_of(c"nvmlDeviceGetClockInfo", CLOCK_GRAPHICS),
            slowed: slowed(reasons, load),
        })
    }

    /// The list of a function that fills an array and says how many there are.
    fn list<T: Copy + Default>(&self, name: &CStr) -> Vec<T> {
        let f: Option<extern "C" fn(Device, *mut c_uint, *mut T) -> Return> =
            unsafe { self.get(name) };
        let Some(f) = f else { return Vec::new() };
        let mut out = vec![T::default(); 64];
        // Once more if there were more than there is room for.
        for _ in 0..2 {
            let mut n = out.len() as c_uint;
            match f(self.device, &mut n, out.as_mut_ptr()) {
                SUCCESS => {
                    out.truncate(n as usize);
                    return out;
                }
                TOO_SMALL => out.resize(n as usize + 16, T::default()),
                _ => return Vec::new(),
            }
        }
        Vec::new()
    }

    /// In bytes. One that both draws and computes is in both lists.
    fn memory_by_process(&self) -> HashMap<u32, u64> {
        let mut out = HashMap::new();
        for name in [
            c"nvmlDeviceGetGraphicsRunningProcesses_v3",
            c"nvmlDeviceGetComputeRunningProcesses_v3",
        ] {
            for p in self.list::<ProcessInfo>(name) {
                // All ones is "not known".
                let used = if p.used == u64::MAX { 0 } else { p.used };
                let most = out.entry(p.pid).or_insert(0);
                *most = used.max(*most);
            }
        }
        out
    }

    /// How much of the card each process took since the last time, 0 to 1.
    fn loads(&mut self) -> HashMap<u32, f32> {
        type F = extern "C" fn(Device, *mut ProcessSample, *mut c_uint, u64) -> Return;
        let f: Option<F> = unsafe { self.get(c"nvmlDeviceGetProcessUtilization") };
        let Some(f) = f else { return HashMap::new() };
        let mut samples = vec![ProcessSample::default(); 256];
        let mut n = samples.len() as c_uint;
        if f(self.device, samples.as_mut_ptr(), &mut n, self.sampled) != SUCCESS {
            return HashMap::new();
        }
        samples.truncate(n as usize);
        let mut latest: HashMap<u32, (u64, f32)> = HashMap::new();
        // It sometimes says nonsense for a process that has just begun.
        for s in samples.iter().filter(|s| s.sm <= 100 && s.pid != 0) {
            self.sampled = self.sampled.max(s.at);
            let of = latest.entry(s.pid).or_default();
            if s.at >= of.0 {
                *of = (s.at, s.sm as f32 / 100.0);
            }
        }
        latest.into_iter().map(|(pid, (_, l))| (pid, l)).collect()
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // This is what lets the card sleep again. The library itself stays loaded.
        unsafe {
            if let Some(shutdown) = self.get::<extern "C" fn() -> Return>(c"nvmlShutdown") {
                shutdown();
            }
        }
    }
}

/// Why the card holds back. It is also said to be at its power limit while it does nothing, when
/// that is only what keeps its clock low.
fn slowed(reasons: u64, load: f32) -> Option<Slowed> {
    if reasons & (SW_THERMAL | HW_THERMAL) != 0 {
        Some(Slowed::Heat)
    } else if reasons & (HW_SLOWDOWN | POWER_BRAKE) != 0
        || (reasons & SW_POWER_CAP != 0 && load > 0.6)
    {
        Some(Slowed::Power)
    } else {
        None
    }
}

/// `DEMO_GPU=<load>` with `,heat` or `,power`: a card for the previews.
pub fn demo() -> Reading {
    let says = std::env::var("DEMO_GPU").unwrap_or_else(|_| "0.55".into());
    let (load, why) = says.split_once(',').unwrap_or((&says, ""));
    let load: f32 = load.parse().unwrap_or(0.55);
    let program = |name: &str, memory: u64, load: f32| Program {
        key: name.to_lowercase(),
        name: name.into(),
        pids: vec![1],
        memory: memory << 20,
        load,
        ..Program::default()
    };
    Reading {
        numbers: Some(Numbers {
            load,
            used: 5325 << 20,
            total: 8151 << 20,
            power: Some(12.0 + 88.0 * load),
            heat: Some(44 + (43.0 * load) as u32),
            clock: Some(1100 + (1400.0 * load) as u32),
            slowed: match why {
                "heat" => Some(Slowed::Heat),
                "power" => Some(Slowed::Power),
                _ => None,
            },
        }),
        programs: vec![
            program("Blender", 3180, load * 0.8),
            program("zen", 940, load * 0.1),
            program("mpv", 310, 0.02),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_structs_are_nvidias() {
        assert_eq!(size_of::<Memory2>(), 40);
        assert_eq!(size_of::<ProcessInfo>(), 24);
        assert_eq!(size_of::<ProcessSample>(), 32);
    }

    #[test]
    fn knows_why_it_is_slow() {
        assert_eq!(slowed(0, 1.0), None);
        // Idle, with its clock held low.
        assert_eq!(slowed(0x01 | SW_POWER_CAP, 0.02), None);
        assert_eq!(slowed(SW_POWER_CAP, 0.97), Some(Slowed::Power));
        assert_eq!(slowed(SW_POWER_CAP | SW_THERMAL, 0.97), Some(Slowed::Heat));
    }

    #[test]
    fn a_program_has_the_name_people_know() {
        assert_eq!(name_of(Some("blender"), "blender"), "blender");
        assert_eq!(name_of(Some("wine64-preloader"), "Hades2.exe"), "Hades2");
        assert_eq!(name_of(Some("zen-bin (deleted)"), "zen"), "zen-bin");
        assert_eq!(name_of(None, "Xorg"), "Xorg");
        let p = Program {
            key: "blender".into(),
            steam: Some("1145350".into()),
            ..Program::default()
        };
        assert!(p.is_app("org.blender.Blender") && p.is_app("steam_app_1145350"));
        assert!(!p.is_app("blender-launcher") && !p.is_app(""));
    }

    /// Wakes the card: `cargo test -- --ignored reads_the_card --nocapture`.
    #[test]
    #[ignore]
    fn reads_the_card() {
        let mut nvml = Nvml::open().expect("NVIDIA's library");
        nvml.loads();
        std::thread::sleep(EVERY);
        println!("{:#?}", nvml.numbers());
        println!("loads {:?}", nvml.loads());
        for (pid, memory) in nvml.memory_by_process() {
            println!("{pid} {} MiB {:?}", memory >> 20, identify(pid));
        }
    }
}
