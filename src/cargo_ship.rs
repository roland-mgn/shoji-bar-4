//! The ship that is loaded while cargo builds.

use crate::cargo_watch::{Build, Kind, Phase, Piece};
use crate::theme::LIVE_FAIL;
use crate::ui::clock_at;
use anti_webui::prelude::*;
use std::cell::RefCell;
use std::time::Duration;

/// Containers, 8 to a row.
const BOXES: usize = 24;
/// Room that is kept for crates that are there already, if there are many of both.
const REUSED_ROW: usize = 8;

pub const COMPILED: u32 = 0xff8a3c;
pub const WARNED: u32 = 0xffd24a;

/// How long a container takes to come down, the ship to leave, and one to fall overboard.
const LANDING: f32 = 0.55;
const SAILING: f32 = 2.6;
const SINKING: f32 = 1.0;

#[derive(ShaderParams, Clone, Copy)]
struct ShipParams {
    boxes: [[f32; 4]; BOXES],
    compiled: Color,
    warned: Color,
    failed: Color,
    app: f32,
    app_kind: f32,
    ratio: f32,
    time: f32,
    dip: f32,
    sail: f32,
    sink: f32,
    splash: f32,
    small: f32,
    id: f32,
}

static SHIP: Shader<ShipParams> =
    Shader::new("live-cargo-ship", include_str!("shaders/cargo_ship.wgsl"));

pub fn preload() {
    SHIP.preload();
}

/// What a container is. The numbers are the shader's.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub enum Freight {
    #[default]
    None = 0,
    /// Its place is kept.
    Expected = 1,
    Reused = 2,
    Compiled = 3,
    Warned = 4,
    Failed = 5,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Voyage {
    #[default]
    Loading,
    /// All went well, so it leaves.
    Off,
    /// A container went overboard.
    Lost,
}

/// What is on the ship.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub boxes: [Freight; BOXES],
    /// How much of the program itself is compiled, if there is one.
    pub app: Option<(f32, Freight)>,
    pub ratio: f32,
    pub voyage: Voyage,
}

fn freight_of(p: &Piece) -> Freight {
    if p.failed {
        Freight::Failed
    } else if p.warnings > 0 {
        Freight::Warned
    } else {
        Freight::Compiled
    }
}

/// Whether it is what the build is for, not something that needs.
fn is_app(p: &Piece) -> bool {
    matches!(p.kind, Kind::Bin | Kind::Test)
}

/// Loads a build on the ship: a container for each crate, or for several if there are too many.
pub fn load(build: &Build) -> Load {
    let (apps, others): (Vec<&Piece>, Vec<&Piece>) = build.compiled().partition(|p| is_app(p));
    let programs = build.programs.max(apps.len());
    let expected = build.expected.saturating_sub(programs).max(others.len());
    let mut done: Vec<&Piece> = others.into_iter().filter(|p| p.done).collect();
    done.sort_by(|a, b| a.end().total_cmp(&b.end()));

    let slots = expected.min(BOXES - build.reused.min(REUSED_ROW));
    let reused = build.reused.min(BOXES - slots);
    let boxes = std::array::from_fn(|i| {
        if i < reused {
            return Freight::Reused;
        }
        let i = i - reused;
        if i >= slots {
            return Freight::None;
        }
        // It comes down when all that is in it is there.
        let (from, to) = (i * expected / slots, (i + 1) * expected / slots);
        match done.get(from..to) {
            Some(all) => all
                .iter()
                .map(|p| freight_of(p))
                .fold(Freight::Compiled, |a, b| if b > a { b } else { a }),
            None => Freight::Expected,
        }
    });
    let app = (programs > 0).then(|| {
        let part = |p: &Piece| match (p.done, p.usual) {
            (true, _) => 1.0,
            (_, Some(u)) if u > 0.0 => (p.took / u).min(0.97),
            // Nobody knows, so ever slower.
            _ => 0.9 * (1.0 - (-p.took / 25.0).exp()),
        };
        let kind = apps
            .iter()
            .map(|p| freight_of(p))
            .fold(Freight::Compiled, |a, b| if b > a { b } else { a });
        let full = apps.iter().map(|p| part(p)).sum::<f32>() / programs as f32;
        // The one that failed is in the water.
        if kind == Freight::Failed {
            (0.0, Freight::Expected)
        } else {
            (full, kind)
        }
    });
    Load {
        boxes,
        app,
        ratio: build.ratio,
        voyage: match build.phase {
            Phase::Done => Voyage::Off,
            Phase::Failed | Phase::TestsFailed => Voyage::Lost,
            _ => Voyage::Loading,
        },
    }
}

/// How things move on the ship, between two frames.
#[derive(Default)]
struct Motion {
    begun: bool,
    /// The clock when the last frame was drawn.
    clock: f32,
    /// Seconds since the first one.
    now: f32,
    /// The same for the sea, which slows down.
    sea: f32,
    seen: [Freight; BOXES],
    landed: [f32; BOXES],
    ended: Option<f32>,
}

impl Motion {
    fn step(&mut self, clock: f32, load: &Load, strained: bool) {
        // The clock starts again when it was stopped.
        let passed = if clock >= self.clock {
            clock - self.clock
        } else {
            clock
        }
        .min(0.2);
        self.clock = clock;
        self.now += passed;
        self.sea += passed * if strained { 0.45 } else { 1.0 };
        // What happened before anyone looked is over.
        let long_ago = self.now - 60.0;
        let mut next = self.now;
        for (i, to) in load.boxes.iter().enumerate() {
            if self.seen[i] < Freight::Reused && *to >= Freight::Reused {
                self.landed[i] = if self.begun && *to != Freight::Reused {
                    // One after the other.
                    next += 0.14;
                    next - 0.14
                } else {
                    long_ago
                };
            }
            self.seen[i] = *to;
        }
        self.ended = match (load.voyage, self.ended) {
            (Voyage::Loading, _) => None,
            (_, Some(at)) => Some(at),
            _ if self.begun => Some(self.now),
            _ => Some(long_ago),
        };
        self.begun = true;
    }

    fn since_end(&self) -> f32 {
        self.ended.map_or(0.0, |at| self.now - at)
    }
}

/// The ship, as wide as there is room, or a small one for the bar. `strained` is whether the
/// system is short of time, which is when it takes less of it.
pub fn cargo_ship(
    small: bool,
    of: impl Fn() -> Option<Load> + 'static,
    strained: impl Fn() -> bool + Copy + 'static,
) -> Div {
    let of = memo(move || of().unwrap_or_default());
    let voyage = memo(move || of.with(|l| l.voyage));
    // The scene after the end is short. Then it is a picture.
    let over = signal(false);
    effect(move || {
        over.set(false);
        if voyage.get() != Voyage::Loading {
            set_timeout(Duration::from_millis(5000), move || over.set(true));
        }
    });
    let quick = clock_at(if small { 12 } else { 30 }, move || {
        !over.get() && !strained()
    });
    let slow = clock_at(if small { 5 } else { 12 }, move || {
        !over.get() && strained()
    });
    let app = follow(
        move || of.with(|l| l.app.map_or(0.0, |a| a.0)),
        Spring::from_ratio(30.0, 1.0),
    );
    let ratio = follow(move || of.with(|l| l.ratio), Spring::from_ratio(30.0, 1.0));
    let motion = RefCell::new(Motion::default());
    let id = crate::ui::shader_id();
    let view = if small {
        div().w(32.0).h(21.0)
    } else {
        div().w_full().h(72.0)
    };
    view.flex_none().fill(move || {
        let strained = strained();
        let clock = if strained { slow.get() } else { quick.get() };
        let load = of.get();
        let mut m = motion.borrow_mut();
        m.step(clock, &load, strained);
        let mut dip = 0.0;
        let boxes = std::array::from_fn(|i| {
            let since = m.now - m.landed[i];
            let k = (since / LANDING).clamp(0.0, 1.0);
            if load.boxes[i] > Freight::Reused && since > LANDING {
                dip += 1.3 * (-(since - LANDING) * 5.0).exp();
            }
            // Not all in the very same color.
            let shade = 0.90 + 0.10 * ((i * 7 % 5) as f32 / 4.0);
            if load.boxes[i] < Freight::Reused {
                [load.boxes[i] as u8 as f32, 0.0, 1.0, 1.0]
            } else {
                let there = (since / 0.2).clamp(0.0, 1.0);
                [
                    load.boxes[i] as u8 as f32,
                    30.0 * (1.0 - k * k),
                    there,
                    shade,
                ]
            }
        });
        let since = m.since_end();
        let sink = if load.voyage == Voyage::Lost {
            (since / SINKING).clamp(0.001, 1.0)
        } else {
            0.0
        };
        SHIP.params(ShipParams {
            boxes,
            compiled: rgb(COMPILED),
            warned: rgb(WARNED),
            failed: rgb(LIVE_FAIL),
            app: if load.app.is_some() { app.get() } else { -1.0 },
            app_kind: load.app.map_or(0.0, |a| a.1 as u8 as f32),
            ratio: ratio.get(),
            time: m.sea,
            dip: dip.min(2.2),
            sail: if load.voyage == Voyage::Off {
                (since / SAILING).clamp(0.0, 1.0)
            } else {
                0.0
            },
            sink,
            splash: if sink >= 1.0 {
                (1.0 - (since - SINKING) / 1.8).clamp(0.0, 1.0).powi(2)
            } else {
                0.0
            },
            small: small as u8 as f32,
            id,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cargo_watch::demo_build;

    fn count(l: &Load, f: Freight) -> usize {
        l.boxes.iter().filter(|b| **b == f).count()
    }

    #[test]
    fn every_crate_gets_a_container_if_there_is_room() {
        // 12 crates and the program, 372 reused, 5 of them done.
        let b = demo_build(Phase::Compiling, 5);
        let l = load(&b);
        assert_eq!(count(&l, Freight::Expected), 7);
        assert_eq!(count(&l, Freight::Compiled) + count(&l, Freight::Warned), 5);
        assert_eq!(count(&l, Freight::Reused), 12);
        assert_eq!(l.app, Some((0.0, Freight::Compiled)));
        assert_eq!(l.voyage, Voyage::Loading);
    }

    #[test]
    fn many_crates_share_containers() {
        let mut b = demo_build(Phase::Compiling, 0);
        let one = b.pieces[0].clone();
        b.pieces = (0..100)
            .map(|i| Piece {
                begun: i as f32,
                done: true,
                warnings: (i == 0) as u32,
                ..one.clone()
            })
            .collect();
        b.expected = 201;
        b.reused = 0;
        let l = load(&b);
        // Half of them are there, and only the first has warnings.
        assert_eq!(count(&l, Freight::Warned), 1);
        assert_eq!(l.boxes[0], Freight::Warned);
        assert_eq!(count(&l, Freight::Compiled), 11);
        assert_eq!(count(&l, Freight::Expected), 12);
    }

    #[test]
    fn a_failed_program_is_in_the_water() {
        let l = load(&demo_build(Phase::Failed, 12));
        assert_eq!(l.voyage, Voyage::Lost);
        assert_eq!(l.app, Some((0.0, Freight::Expected)));
        assert_eq!(load(&demo_build(Phase::Done, 13)).voyage, Voyage::Off);
    }

    #[test]
    fn containers_come_down_one_after_the_other() {
        let mut m = Motion::default();
        let mut l = Load::default();
        l.boxes[0] = Freight::Compiled;
        m.step(0.0, &l, false);
        // Those that were there when it opened just stand there.
        assert!(m.now - m.landed[0] > 10.0);
        l.boxes[1] = Freight::Compiled;
        l.boxes[2] = Freight::Warned;
        m.step(0.1, &l, false);
        assert!((m.landed[2] - m.landed[1] - 0.14).abs() < 1e-4);
        // The clock was stopped and starts again.
        m.step(0.05, &l, false);
        assert!((m.now - 0.15).abs() < 1e-4);
        l.voyage = Voyage::Off;
        m.step(0.10, &l, true);
        m.step(0.20, &l, true);
        assert!((m.since_end() - 0.1).abs() < 1e-4);
        assert!(m.sea < m.now);
    }

    #[test]
    fn the_shader_compiles() {
        anti_webui::wgpu::check_shader(&SHIP).unwrap();
    }
}
