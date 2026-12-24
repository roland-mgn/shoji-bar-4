//! Runs scenarios, each on a thread of its own, and says how far they are.

use crate::clean;
use crate::scenario::{self, Scenario};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long files stay after a test, to be opened, run and dragged.
const KEPT: Duration = Duration::from_secs(120);
/// How long it is said why one couldn't run.
const TOLD: Duration = Duration::from_secs(8);

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Working,
    /// Over, but its files are still there.
    Keeping,
    CantRun(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub run: u32,
    pub scenario: &'static Scenario,
    /// What it was started with, if with others.
    pub group: Option<&'static str>,
    pub phase: Phase,
    pub says: String,
    pub began: Instant,
    /// When nothing of it is left.
    pub ends: Instant,
}

struct Run {
    id: u32,
    scenario: &'static Scenario,
    view: Mutex<View>,
    stopped: Mutex<bool>,
    wake: Condvar,
}

#[derive(Clone, Default)]
pub struct Lab {
    runs: Arc<Mutex<Vec<Arc<Run>>>>,
}

type Undo = Box<dyn FnOnce() + Send>;

/// What a scenario has to work with.
pub struct Ctx {
    run: Arc<Run>,
    undo: Mutex<Vec<Undo>>,
}

impl Ctx {
    pub fn id(&self) -> u32 {
        self.run.id
    }

    pub fn stopped(&self) -> bool {
        *self.run.stopped.lock().unwrap()
    }

    /// Ends it as if someone had stopped it.
    pub fn quit(&self) {
        self.run.stop();
    }

    /// Waits, and says whether to go on.
    pub fn sleep(&self, d: Duration) -> bool {
        let guard = self.run.stopped.lock().unwrap();
        let (guard, _) = self
            .run
            .wake
            .wait_timeout_while(guard, d, |stopped| !*stopped)
            .unwrap();
        !*guard
    }

    pub fn secs(&self, s: f32) -> bool {
        self.sleep(Duration::from_secs_f32(s))
    }

    /// What goes on, for the window.
    pub fn say(&self, what: impl Into<String>) {
        self.run.view.lock().unwrap().says = what.into();
    }

    /// Done once all of it is over, the last one first.
    pub fn at_end(&self, f: impl FnOnce() + Send + 'static) {
        self.undo.lock().unwrap().push(Box::new(f));
    }

    /// A new folder that is deleted at the end.
    pub fn folder(&self, name: &str) -> Result<PathBuf, String> {
        let dir = clean::base().join(name);
        clean::remove(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| format!("No place for files: {e}"))?;
        let gone = dir.clone();
        self.at_end(move || clean::remove(&gone));
        Ok(dir)
    }

    pub fn own_folder(&self) -> Result<PathBuf, String> {
        self.folder(&format!("files-{}", self.id()))
    }
}

impl Lab {
    pub fn views(&self) -> Vec<View> {
        let runs = self.runs.lock().unwrap();
        runs.iter()
            .map(|r| r.view.lock().unwrap().clone())
            .collect()
    }

    /// Starts one, or all it stands for. What would get in its way is stopped before.
    pub fn start(&self, s: &'static Scenario) {
        self.start_in(s, None);
    }

    fn start_in(&self, s: &'static Scenario, group: Option<&'static str>) {
        if !s.starts.is_empty() {
            for part in scenario::parts(s) {
                self.start_in(part, Some(s.id));
            }
            return;
        }
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let now = Instant::now();
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut length = Duration::from_secs(s.secs);
        if s.keeps {
            length += KEPT;
        }
        let run = Arc::new(Run {
            id,
            scenario: s,
            view: Mutex::new(View {
                run: id,
                scenario: s,
                group,
                phase: Phase::Working,
                says: String::new(),
                began: now,
                ends: now + length,
            }),
            stopped: Mutex::new(false),
            wake: Condvar::new(),
        });
        let in_the_way: Vec<Arc<Run>> = {
            let mut runs = self.runs.lock().unwrap();
            let old = runs
                .iter()
                .filter(|r| r.scenario.id == s.id || (s.alone && r.scenario.kind == s.kind))
                .cloned()
                .collect();
            runs.push(run.clone());
            old
        };
        for r in &in_the_way {
            r.stop();
        }
        let lab = self.clone();
        std::thread::spawn(move || {
            // Its files may be in the same place.
            while lab.has_any(&in_the_way) {
                std::thread::sleep(Duration::from_millis(30));
            }
            let ctx = Ctx {
                run: run.clone(),
                undo: Mutex::default(),
            };
            let result = if ctx.stopped() { Ok(()) } else { (s.run)(&ctx) };
            match result {
                Ok(()) if s.keeps && !ctx.stopped() => {
                    {
                        let mut v = run.view.lock().unwrap();
                        v.phase = Phase::Keeping;
                        v.ends = Instant::now() + KEPT;
                    }
                    ctx.sleep(KEPT);
                }
                Ok(()) => {}
                Err(why) => {
                    {
                        let mut v = run.view.lock().unwrap();
                        v.phase = Phase::CantRun(why);
                        v.ends = Instant::now() + TOLD;
                    }
                    ctx.sleep(TOLD);
                }
            }
            while let Some(f) = { ctx.undo.lock().unwrap().pop() } {
                f();
            }
            lab.runs.lock().unwrap().retain(|r| r.id != run.id);
        });
    }

    fn has_any(&self, of: &[Arc<Run>]) -> bool {
        let runs = self.runs.lock().unwrap();
        of.iter().any(|o| runs.iter().any(|r| r.id == o.id))
    }

    pub fn stop(&self, run: u32) {
        let run = self.runs.lock().unwrap().iter().find(|r| r.id == run).cloned();
        if let Some(r) = run {
            r.stop();
        }
    }

    pub fn stop_all(&self) {
        let runs = self.runs.lock().unwrap().clone();
        for r in runs {
            r.stop();
        }
    }
}

impl Run {
    fn stop(&self) {
        *self.stopped.lock().unwrap() = true;
        self.wake.notify_all();
        self.view.lock().unwrap().says = "Cleaning up".into();
    }
}
