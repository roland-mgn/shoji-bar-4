//! The two pictures of the downloads' island: how fast a file came, and Pac-Man eating packages.

use crate::theme::{PAC_YELLOW, live_faint};
use crate::transfers::{PacmanTrack, SpeedTrace};
use crate::ui::clock_at;
use anti_webui::prelude::*;
use std::cell::Cell;

#[derive(ShaderParams, Clone, Copy)]
struct GraphParams {
    slots: [[f32; 4]; 16],
    accent: Color,
    faint: Color,
    progress: f32,
    tip: f32,
    scale: f32,
    sweep: f32,
}

static GRAPH: Shader<GraphParams> =
    Shader::new("live-speed-graph", include_str!("shaders/speed_graph.wgsl"));

#[derive(ShaderParams, Clone, Copy)]
struct PacmanParams {
    accent: Color,
    faint: Color,
    robe: Color,
    ghost: [f32; 4],
    at: f32,
    arrived: f32,
    chew: f32,
    finish: f32,
    small: f32,
    lunge: f32,
    face: f32,
}

static PACMAN: Shader<PacmanParams> =
    Shader::new("live-pacman", include_str!("shaders/pacman.wgsl"));

pub fn preload() {
    GRAPH.preload();
    PACMAN.preload();
}

/// What the graph of a transfer shows.
#[derive(Clone, Copy, PartialEq)]
pub struct Speeds {
    pub trace: SpeedTrace,
    /// How far the file is, if its size is known.
    pub ratio: Option<f32>,
    pub active: bool,
    pub accent: Color,
}

/// The speed over the part of the file that is done. It fills the width it is given.
pub fn speed_graph(height: f32, of: impl Fn() -> Speeds + 'static) -> Div {
    let of = memo(of);
    // In steps of about a pixel, so that a big file doesn't ask for frames all the time.
    let progress = follow(
        move || (of.with(|s| s.ratio).unwrap_or(0.0) * 720.0).round() / 720.0,
        Spring::from_ratio(90.0, 1.0),
    );
    // It only gets taller, so what is drawn never jumps up again.
    let tallest = Cell::new(0.0f32);
    let scale = follow(
        move || {
            let peak = of.with(|s| s.trace.peak()) * 1.15;
            if peak > tallest.get() * 1.02 {
                tallest.set(peak);
            }
            tallest.get()
        },
        Spring::from_ratio(70.0, 1.0),
    );
    let tip = follow(
        move || {
            let step = (tallest_step(of.with(|s| s.trace.peak()))).max(1.0);
            (of.with(|s| s.trace.tip()) / step).round() * step
        },
        Spring::from_ratio(60.0, 1.0),
    );
    let unknown = memo(move || of.with(|s| s.ratio.is_none()));
    let sweep = clock_at(30, move || unknown.get() && of.with(|s| s.active));
    let accent = follow(
        move || of.with(|s| s.accent),
        Transition::ms(300).ease_out(),
    );
    div().w_full().h(height).flex_none().fill(move || {
        GRAPH.params(GraphParams {
            slots: of.with(|s| s.trace.packed()),
            accent: accent.get(),
            faint: live_faint(),
            progress: progress.get(),
            tip: tip.get().max(0.0),
            scale: scale.get(),
            sweep: if unknown.get() {
                (sweep.get() / 2.4).fract()
            } else {
                -1.0
            },
        })
    })
}

fn tallest_step(peak: f32) -> f32 {
    peak / 50.0
}

/// How many dots he eats in a second.
const BITES: f32 = 2.6;
/// The ghosts, who take turns: Blinky, Pinky, Inky and Clyde.
const GHOSTS: [u32; 4] = [0xff4b4b, 0xffa6d9, 0x4fe0f0, 0xffb454];

/// A ghost behind Pac-Man, and what he does about it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Chase {
    /// How far the ghost is behind him, in pixels, and how much of it can be seen.
    behind: f32,
    seen: f32,
    scared: f32,
    /// How far he has gone after it.
    lunge: f32,
    face: f32,
    robe: usize,
}

const ALONE: Chase = Chase {
    behind: 0.0,
    seen: 0.0,
    scared: 0.0,
    lunge: 0.0,
    face: 1.0,
    robe: 0,
};

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What goes on behind him `t` seconds in, with `room` pixels there. One ghost in each half minute,
/// at no regular time. Every other one gets a surprise: he turns round, and it flees.
fn chase(t: f32, room: f32) -> Chase {
    const EACH: f32 = 30.0;
    let n = (t / EACH).floor();
    // The first one comes early, for short upgrades to have one too.
    let wait = if n < 1.0 {
        7.0
    } else {
        ((n * 12.9898).sin() * 43758.547).fract().abs() * 18.0
    };
    let t = t - n * EACH - wait;
    if !(0.0..8.0).contains(&t) || room < 46.0 {
        return ALONE;
    }
    let n = n as usize;
    let far = room.min(96.0);
    let robe = n % GHOSTS.len();
    let near = 23.0 + 2.5 * (t * 5.0).sin();
    let comes = far + (near - far) * smooth(0.0, 2.6, t);
    if n % 2 == 1 {
        // It gives up.
        let leaves = smooth(4.2, 7.2, t);
        return Chase {
            behind: comes + (far - comes) * leaves,
            seen: smooth(0.0, 0.7, t) * (1.0 - smooth(5.6, 7.2, t)),
            robe,
            ..ALONE
        };
    }
    let turned = smooth(3.4, 3.75, t) * (1.0 - smooth(6.1, 6.5, t));
    let flees = smooth(3.6, 5.7, t);
    Chase {
        behind: comes + (far + 14.0 - comes) * flees,
        seen: smooth(0.0, 0.7, t) * (1.0 - smooth(4.9, 5.7, t)),
        scared: smooth(3.4, 3.6, t),
        lunge: -(far * 0.36).min(30.0) * smooth(3.7, 5.2, t) * (1.0 - smooth(6.3, 7.6, t)),
        face: 1.0 - 2.0 * turned,
        robe,
    }
}

/// How far along he is. Downloading is the first half of the way and installing the second, so he
/// also moves while nothing is installed yet. What was downloaded before counts for both.
fn way(t: &PacmanTrack) -> f32 {
    let Some(total) = t.total.filter(|n| *n > 0) else {
        return 0.0;
    };
    let arrived = t.downloaded.max(t.processed);
    ((arrived + t.processed) as f32 / (2 * total) as f32).clamp(0.0, 1.0)
}

/// Pac-Man on his way through the packages, or only him if `small`.
pub fn pacman(small: bool, of: impl Fn() -> Option<PacmanTrack> + 'static) -> Div {
    let of = memo(move || of().unwrap_or_default());
    let slow = Spring::from_ratio(40.0, 1.0);
    let at = follow(move || of.with(way), slow);
    let arrived = follow(
        move || {
            of.with(|t| match t.total {
                Some(n) if n > 0 => t.downloaded.max(t.processed) as f32 / n as f32,
                _ => 1.0,
            })
        },
        slow,
    );
    let finish = follow(
        move || {
            of.with(|t| {
                if t.done {
                    1.0f32
                } else if t.finishing {
                    0.5
                } else {
                    0.0
                }
            })
        },
        slow,
    );
    // He eats for as long as it goes on.
    let time = clock_at(if small { 20 } else { 40 }, move || !of.with(|t| t.done));
    let width = signal(300.0f32);
    let view = if small {
        div().size(15.0)
    } else {
        div().w_full().h(22.0)
    };
    view.flex_none()
        .on_resized(move |w, _| width.set_if_changed(w))
        .fill(move || {
            let t = time.get();
            let room = at.get() * (width.get() - 37.0);
            let c = if small || finish.get() > 0.01 {
                ALONE
            } else {
                chase(t, room)
            };
            PACMAN.params(PacmanParams {
                accent: rgb(PAC_YELLOW),
                faint: live_faint(),
                robe: rgb(GHOSTS[c.robe]),
                ghost: [-c.behind, c.seen, c.scared, t],
                at: at.get(),
                arrived: arrived.get(),
                chew: t * BITES,
                finish: finish.get(),
                small: small as u8 as f32,
                lunge: c.lunge,
                face: c.face,
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn he_moves_while_downloading_and_ends_at_the_end() {
        let t = |downloaded, processed, total| {
            way(&PacmanTrack {
                downloaded,
                processed,
                total,
                ..Default::default()
            })
        };
        assert_eq!(t(0, 0, Some(40)), 0.0);
        assert_eq!(t(20, 0, Some(40)), 0.25);
        assert_eq!(t(40, 40, Some(40)), 1.0);
        // All of it was downloaded before.
        assert_eq!(t(0, 10, Some(40)), 0.25);
        assert_eq!(t(5, 0, None), 0.0);
    }

    #[test]
    fn ghosts_come_seldom_and_never_jump() {
        let mut seen = 0;
        let mut last = chase(0.0, 200.0);
        for i in 1..12_000 {
            let c = chase(i as f32 / 100.0, 200.0);
            seen += (c.seen > 0.0) as u32;
            assert!((c.lunge - last.lunge).abs() < 1.0, "he jumps at {i}");
            if c.seen > 0.05 && last.seen > 0.05 {
                assert!((c.behind - last.behind).abs() < 2.0, "it jumps at {i}");
                assert!(c.behind + c.lunge > 12.0, "they run into each other at {i}");
            }
            last = c;
        }
        assert!((1200..3600).contains(&seen), "{seen}");
        assert_eq!(chase(10.0, 20.0), ALONE);
    }

    #[test]
    fn the_shaders_compile() {
        anti_webui::wgpu::check_shader(&GRAPH).unwrap();
        anti_webui::wgpu::check_shader(&PACMAN).unwrap();
    }
}
