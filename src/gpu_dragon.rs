//! The dragon that lives on the graphics card: it sleeps while there is nothing to do, breathes
//! a little fire when there is, and stands in flames when the card has to slow down.
//!
//! It is pixel art, so it is worked out here once for each picture, few times a second, and the
//! shader only looks the pixels up. The bar's own graphics draw that, never the card it is about.

use crate::ui::clock_at;
use anti_webui::prelude::*;
use std::time::Duration;

const W: usize = 64;
const H: usize = 43;
/// It is drawn as if there was so much more room on its left.
const LEFT: usize = 30;
/// The box it takes. A bit more than its pixels need, for each to be a whole number of the screen's.
pub const WIDE: f32 = 122.0;
pub const TALL: f32 = 82.0;
/// Four pixels to a number and four numbers to a vector.
const PACKED: usize = (W * H).div_ceil(16);

/// All its colors. They have numbers below 64, and the first is none.
const COLORS: [u32; 47] = [
    0, //
    0x0b2427, 0x1f5a2c, 0x4a8f14, 0x76b900, 0xa6dc3a, // its skin
    0x6b5a3e, 0xc2a866, 0xead894, 0xf8ebb8, // its belly
    0x3b2a12, 0x9a6f1c, 0xe0b13a, 0xffe48a, // gold
    0x0b2427, 0x174a30, 0x256b2a, 0x358a26, // the wing
    0x0a1d22, 0x12382a, 0x1b4f28, 0x256b2a, // the wing behind it
    0x33101c, 0x7a2333, 0xc9505a, // its mouth
    0x5a1f2e, 0xb5352c, 0xf0692a, 0xffb13d, 0xffe88a, // flames
    0xffffff, //
    0x4a5a70, 0x2a3546, 0x161d29, 0xe8c25a, 0xa87f32, // the card and its pins
    0xb5e35c, 0x3d6b1f, 0x76b900, 0x2c4a22, // the card's lights
    0x0d1a24, 0x93d321, // its eye and what it snores
    0x1c5a3c, 0x4f9a1a, 0x9fdc2a, 0xe2f97f, 0xffffff, // its fire
];

/// Colors that follow each other, from the outline to the brightest: the first and how many.
#[derive(Clone, Copy)]
struct Ramp(u8, u8);

const SKIN: Ramp = Ramp(1, 5);
const BELLY: Ramp = Ramp(6, 4);
const GOLD: Ramp = Ramp(10, 4);
const WING: Ramp = Ramp(14, 4);
const WING_BEHIND: Ramp = Ramp(18, 4);
const MOUTH: Ramp = Ramp(22, 3);
const FLAME: Ramp = Ramp(25, 5);
const WHITE: u8 = 30;
const CARD: u8 = 31;
const PIN: u8 = 34;
const LIGHTS: u8 = 36;
const INK: u8 = 40;
const SNORE: u8 = 41;
const SNORE_FAINT: u8 = 37;
const FIRE: Ramp = Ramp(42, 5);

#[derive(ShaderParams, Clone, Copy)]
struct DragonParams {
    cells: [[f32; 4]; PACKED],
    colors: [[f32; 4]; COLORS.len()],
    id: f32,
}

static DRAGON: Shader<DragonParams> =
    Shader::new("live-gpu-dragon", include_str!("shaders/gpu_dragon.wgsl"));

pub fn preload() {
    DRAGON.preload();
}

fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

fn unit(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = unit((x - from) / (to - from));
    t * t * (3.0 - 2.0 * t)
}

type P = (f32, f32);

// Shapes: how far a place is from their edge, less than nothing inside.

fn oval(c: P, r: P) -> impl Fn(f32, f32) -> f32 {
    move |x, y| {
        let (u, v) = (x - c.0, y - c.1);
        let k0 = (u / r.0).hypot(v / r.1);
        let k1 = (u / r.0 / r.0).hypot(v / r.1 / r.1).max(1e-6);
        k0 * (k0 - 1.0) / k1
    }
}

/// A limb from `a` to `b`, as thick as `ra` and `rb` there.
fn limb(a: P, b: P, ra: f32, rb: f32) -> impl Fn(f32, f32) -> f32 {
    move |x, y| {
        let (u, v) = (b.0 - a.0, b.1 - a.1);
        let long = (u * u + v * v).max(1e-6);
        let h = unit(((x - a.0) * u + (y - a.1) * v) / long);
        (x - a.0 - u * h).hypot(y - a.1 - v * h) - mix(ra, rb, h)
    }
}

fn corners(p: &[P]) -> impl Fn(f32, f32) -> f32 {
    move |x, y| {
        let (mut d, mut inside) = (f32::MAX, false);
        let mut j = p.len() - 1;
        for i in 0..p.len() {
            let (a, b) = (p[i], p[j]);
            let (ex, ey) = (b.0 - a.0, b.1 - a.1);
            let (wx, wy) = (x - a.0, y - a.1);
            let t = unit((wx * ex + wy * ey) / (ex * ex + ey * ey).max(1e-6));
            d = d.min((wx - ex * t).hypot(wy - ey * t));
            let sides = [y >= a.1, y < b.1, ex * wy > ey * wx];
            if sides == [true; 3] || sides == [false; 3] {
                inside = !inside;
            }
            j = i;
        }
        if inside { -d } else { d }
    }
}

/// `a` and `b` as one, grown together over `k`.
fn grown(
    k: f32,
    a: impl Fn(f32, f32) -> f32,
    b: impl Fn(f32, f32) -> f32,
) -> impl Fn(f32, f32) -> f32 {
    move |x, y| {
        let (a, b) = (a(x, y), b(x, y));
        let h = unit(0.5 + 0.5 * (b - a) / k);
        mix(b, a, h) - k * h * (1.0 - h)
    }
}

/// How a shape is painted.
#[derive(Clone, Copy)]
struct Paint {
    ramp: Ramp,
    /// How far in it is as round as it gets.
    round: f32,
    outline: f32,
    lighter: f32,
    /// How much of the light of its fire is on it.
    lit: f32,
}

fn paint(ramp: Ramp, round: f32) -> Paint {
    Paint {
        ramp,
        round,
        outline: 0.95,
        lighter: 0.0,
        lit: 0.0,
    }
}

impl Paint {
    fn outline(self, outline: f32) -> Self {
        Self { outline, ..self }
    }
    fn lighter(self, lighter: f32) -> Self {
        Self { lighter, ..self }
    }
    fn lit(self, lit: f32) -> Self {
        Self { lit, ..self }
    }
}

/// Something round and hot: where, how large, and how far it has burnt down.
type Spark = (f32, f32, f32, f32);

struct Picture {
    cells: [u8; W * H],
}

impl Picture {
    fn dot(&mut self, x: f32, y: f32, color: u8) {
        let (x, y) = ((x + 0.5).floor() - LEFT as f32, (y + 0.5).floor());
        if x >= 0.0 && y >= 0.0 && x < W as f32 && y < H as f32 {
            self.cells[y as usize * W + x as usize] = color;
        }
    }

    fn line(&mut self, a: P, b: P, color: u8) {
        let n = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil().max(1.0);
        for i in 0..=n as usize {
            let k = i as f32 / n;
            self.dot(mix(a.0, b.0, k), mix(a.1, b.1, k), color);
        }
    }

    fn shape(&mut self, f: impl Fn(f32, f32) -> f32, p: Paint) {
        self.shape_in(f, |_, _| -1.0, p);
    }

    /// The part of a shape that is in `mask`, with the light from the top left.
    fn shape_in(&mut self, f: impl Fn(f32, f32) -> f32, mask: impl Fn(f32, f32) -> f32, p: Paint) {
        let Ramp(first, n) = p.ramp;
        let high = |x: f32, y: f32| {
            let m = unit(-f(x, y) / p.round);
            p.round * (1.0 - (1.0 - m) * (1.0 - m)).max(0.0).sqrt()
        };
        for row in 0..H {
            let y = row as f32;
            let mut col = 0;
            while col < W {
                let x = (col + LEFT) as f32;
                let at = row * W + col;
                let d = f(x, y);
                if d >= 0.0 {
                    // Nothing of it can be nearer than about that.
                    col += (d * 0.5).max(1.0) as usize;
                    continue;
                }
                col += 1;
                if mask(x, y) >= 0.0 {
                    continue;
                }
                if p.outline > 0.0 && d > -p.outline {
                    self.cells[at] = first;
                    continue;
                }
                let gx = high(x + 0.7, y) - high(x - 0.7, y);
                let gy = high(x, y + 0.7) - high(x, y - 0.7);
                let long = (gx * gx + gy * gy + 1.4 * 1.4).sqrt();
                let light = (0.42 * gx + 0.78 * gy + 0.7) / long * 0.66
                    + 0.27
                    + p.lighter
                    + p.lit * unit((x - 58.0) / 22.0) * 0.5;
                let step = (light * (n - 1) as f32).floor() + 1.0;
                self.cells[at] = first + step.clamp(1.0, (n - 1) as f32) as u8;
            }
        }
    }

    /// Sparks that melt into each other. `color` is told how much of them there is at a pixel and
    /// how fresh it is, both added up.
    fn sparks(&mut self, sparks: &[Spark], rows: usize, color: impl Fn(f32, f32) -> Option<u8>) {
        let mut heat = [(0.0f32, 0.0f32); W * H];
        for &(cx, cy, r, age) in sparks {
            let reach = r.abs() * std::f32::consts::SQRT_2;
            if reach < 0.05 {
                continue;
            }
            let span = |c: f32, end: usize| {
                let from = (c - reach).ceil().clamp(0.0, end as f32) as usize;
                let to = ((c + reach).floor() + 1.0).clamp(0.0, end as f32) as usize;
                from..to
            };
            let cx = cx - LEFT as f32;
            for y in span(cy, rows) {
                for x in span(cx, W) {
                    let far = (x as f32 - cx).powi(2) + (y as f32 - cy).powi(2);
                    let k = 1.0 - far / (reach * reach);
                    if k > 0.0 {
                        let h = &mut heat[y * W + x];
                        h.0 += k;
                        h.1 += k * (1.0 - age);
                    }
                }
            }
        }
        for (cell, (e, c)) in self.cells.iter_mut().zip(heat) {
            if e > 0.0
                && let Some(color) = color(e, c)
            {
                *cell = color;
            }
        }
    }

    fn packed(&self) -> [[f32; 4]; PACKED] {
        std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                (0..4).fold(0u32, |all, k| {
                    let cell = self.cells.get((i * 4 + j) * 4 + k).copied().unwrap_or(0);
                    all | (cell as u32) << (k * 6)
                }) as f32
            })
        })
    }
}

/// How it is at one moment. What gets faster with the load is counted up on its own, or it would
/// jump each time the load changes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    begun: bool,
    clock: f32,
    /// 0 to 1, and how far the flames under it are up. Both come slowly.
    load: f32,
    hot: f32,
    time: f32,
    breath: f32,
    wings: f32,
    tail: f32,
    lights: f32,
    fire: f32,
}

impl Pose {
    fn step(&mut self, clock: f32, load: f32, hot: f32) {
        // The clock starts again when it was stopped.
        let passed = if clock >= self.clock {
            clock - self.clock
        } else {
            clock
        }
        .min(0.3);
        self.clock = clock;
        let near = if self.begun {
            1.0 - 0.65f32.powf(passed * 12.0)
        } else {
            1.0
        };
        self.begun = true;
        self.load += (load - self.load) * near;
        self.hot += (hot - self.hot) * near;
        let v = self.load;
        self.time += passed;
        self.breath += passed * (1.5 + 2.5 * v);
        self.wings += passed * (3.0 + 8.0 * v);
        self.tail += passed * (1.3 + 2.0 * v);
        self.lights += passed * (1.0 + 5.0 * v);
        self.fire = (self.fire + passed * (1.1 + 0.7 * smooth(0.26, 1.0, v))).fract();
    }

    /// How far it is awake.
    fn awake(&self) -> f32 {
        smooth(0.06, 0.24, self.load)
    }

    fn head(&self) -> P {
        let w = self.awake();
        (
            mix(70.0, 67.0, w),
            mix(30.6, 11.4, w) + self.breath.sin() * mix(0.3, 0.2, w),
        )
    }

    /// How far its mouth is open.
    fn open(&self) -> f32 {
        smooth(0.1, 0.26, self.load)
    }

    /// The end of its jaw.
    fn jaw(&self) -> P {
        let ((hx, hy), lean) = (self.head(), self.open() * 0.42);
        (
            hx + 1.5 + lean.cos() * 8.4,
            hy + 3.4 + lean.sin() * 8.4 + 0.4,
        )
    }

    fn draw(&self) -> Picture {
        const UP: [P; 10] = [
            (0.0, 0.0),
            (-3.0, -9.0),
            (-2.5, -10.0),
            (-13.0, -11.0),
            (-9.5, -6.0),
            (-14.0, -3.0),
            (-8.5, -1.5),
            (-9.0, 0.5),
            (-6.0, 1.5),
            (-4.0, 3.0),
        ];
        const FOLDED: [P; 10] = [
            (0.0, 0.0),
            (-4.0, -2.6),
            (-3.4, -3.4),
            (-13.0, -0.2),
            (-10.0, 0.8),
            (-13.0, 2.0),
            (-9.0, 2.4),
            (-10.0, 3.6),
            (-6.0, 3.6),
            (-3.0, 4.0),
        ];
        let (v, hot, t) = (self.load, self.hot, self.time);
        let mut p = Picture { cells: [0; W * H] };

        // How far it is awake, lit by its fire, and has its wings up.
        let w = self.awake();
        let roar = smooth(0.26, 1.0, v);
        let flying = smooth(0.12, 0.5, v);
        let breath = self.breath.sin();
        let flap = self.wings.sin() * w;

        if hot > 0.02 {
            let mut sparks = Vec::with_capacity(78);
            for i in 0..13 {
                let n = i as f32;
                // All of them on the card.
                let x = 36.0 + n * 4.15;
                let high =
                    (11.0 + 6.0 * (n * 2.1 + t * 1.7).sin() + 3.0 * (n * 5.3 - t * 3.0).sin())
                        * hot;
                for j in 0..6 {
                    let speed = 1.0 + 0.13 * (i % 3) as f32;
                    let a = (t * speed + j as f32 / 6.0 + n * 0.37).fract();
                    sparks.push((
                        x + (t * 6.0 + n * 1.7 + a * 4.0).sin() * 1.6 * a,
                        37.0 - a * high,
                        3.6 * (1.0 - a * 0.8) * hot,
                        a,
                    ));
                }
            }
            p.sparks(&sparks, 38, |e, c| {
                let k = (c / e * 0.95 + e * 0.06 - 0.12).clamp(0.0, 0.99);
                (e > 0.35).then_some(FLAME.0 + (k * 5.0) as u8)
            });
        }

        // The card, its pins and its lights.
        for x in 32..90 {
            for y in 36..40 {
                let shade = match y {
                    36 => 0,
                    39 => 2,
                    _ => 1,
                };
                p.dot(x as f32, y as f32, CARD + shade);
            }
        }
        for i in 0..11 {
            let x = 35.0 + i as f32 * 5.0;
            p.dot(x, 40.0, PIN);
            p.dot(x + 1.0, 40.0, PIN + 1);
            p.dot(x, 41.0, PIN + 1);
        }
        for i in 0..8 {
            let x = 37.0 + i as f32 * 7.0;
            let on = (self.lights + i as f32 * 1.3).sin() > 0.2 - v && w > 0.3;
            let off = u8::from(!on);
            p.dot(x, 38.0, LIGHTS + off);
            p.dot(x + 1.0, 38.0, LIGHTS + 2 + off);
        }

        let (bx, by) = (55.0, mix(30.0, 27.4, w) - breath * 0.35);
        let (brx, bry) = (mix(13.0, 9.4, w), mix(6.0, 8.4, w) + breath * 0.4);
        let (hx, hy) = self.head();

        let wing = |p: &mut Picture, aside: f32, ramp: Ramp, k: f32| {
            let root = (bx + 1.5 + aside, by - bry * 0.62);
            let u = flying * k;
            let at: [P; 10] = std::array::from_fn(|i| {
                let (up, folded) = (UP[i], FOLDED[i]);
                let beat = 1.0 + 0.13 * flap * f32::from(up.1 < 0.0);
                (
                    root.0 + mix(folded.0, up.0, u),
                    root.1 + mix(folded.1, up.1 * beat, u),
                )
            });
            p.shape(corners(&at), paint(ramp, 2.4).outline(0.8));
        };
        wing(&mut p, 5.0, WING_BEHIND, 0.88);

        // Its tail goes round it while it sleeps.
        let sway = self.tail.sin() * 1.6 * w;
        if w >= 0.5 {
            let (mid, end) = ((bx - 13.0, 33.4), (bx - 19.0 + sway * 0.4, 30.5));
            let tail = grown(
                2.0,
                grown(
                    2.0,
                    limb((bx - 4.0, 31.0), mid, 4.4, 3.0),
                    limb(mid, end, 3.0, 2.0),
                ),
                limb(end, (bx - 20.0 + sway, 25.5), 2.0, 1.2),
            );
            p.shape(tail, paint(SKIN, 3.0));
            let (x, y) = (bx - 20.0 + sway, 22.8);
            let tip = [
                (x, y - 4.2),
                (x + 2.8, y + 0.2),
                (x + 0.4, y + 3.4),
                (x - 2.8, y + 0.6),
            ];
            p.shape(corners(&tip), paint(GOLD, 2.0).outline(0.6));
        }

        let body = grown(
            4.0,
            oval((bx, by), (brx, bry)),
            limb(
                (bx + 3.0, by - 3.0),
                (hx - 2.5, hy + 2.4),
                mix(5.5, 5.6, w),
                mix(4.6, 4.0, w),
            ),
        );
        p.shape(&body, paint(SKIN, 6.5).lit(roar));
        if w > 0.35 {
            p.shape_in(
                oval((bx + 5.8, by + 1.4), (4.4, 7.0)),
                |x, y| body(x, y) + 1.1,
                paint(BELLY, 5.0).outline(0.0).lit(roar * 0.6),
            );
            for k in 0..2 {
                for x in -3i32..4 {
                    let bend = if x.abs() > 2 { -1.0 } else { 0.0 };
                    let x = (bx + 5.8 + x as f32 + 0.5).floor();
                    let y = (by - 0.6 + k as f32 * 4.0 + bend + 0.5).floor();
                    if body(x, y) < -1.5 {
                        p.dot(x, y, BELLY.0 + 1);
                    }
                }
            }
        }

        // Its legs, with two claws.
        let thigh = oval(
            (bx - 2.5, mix(32.4, 31.4, w)),
            (mix(6.0, 6.2, w), mix(3.4, 4.6, w)),
        );
        p.shape(thigh, paint(SKIN, 4.0).outline(0.7));
        p.shape(
            oval((bx + 2.4, 34.6), (4.4, 1.9)),
            paint(SKIN, 2.0).outline(0.6),
        );
        p.dot(bx + 6.0, 35.0, GOLD.0 + 3);
        p.dot(bx + 4.0, 35.0, GOLD.0 + 3);
        p.shape(
            oval((mix(66.0, bx + 11.0, w), 34.6), (3.4, 1.8)),
            paint(SKIN, 2.0).outline(0.6),
        );
        if w < 0.5 {
            let tail = grown(
                2.0,
                grown(
                    2.0,
                    limb((43.5, 31.0), (45.0, 34.0), 3.2, 3.0),
                    limb((45.0, 34.0), (58.0, 35.4), 3.0, 2.4),
                ),
                limb((58.0, 35.4), (70.0, 35.0), 2.4, 1.5),
            );
            p.shape(tail, paint(SKIN, 2.6).outline(0.8));
            let tip = [(70.0, 32.8), (75.5, 34.8), (71.0, 37.0), (68.6, 35.0)];
            p.shape(corners(&tip), paint(GOLD, 2.0).outline(0.6));
        }
        wing(&mut p, 0.0, WING, 1.0);
        if w > 0.6 {
            let arm = limb(
                (bx + 7.5, by + 0.4),
                (bx + 11.4, by + 2.4 + flap * 0.6),
                2.2,
                1.6,
            );
            p.shape(arm, paint(SKIN, 2.0).outline(0.7));
        }

        // Its head: the far horn, the jaw, the mouth, the snout, the near horn.
        let horn = |p: &mut Picture, a: P, b: P, r: f32| {
            p.shape(limb(a, b, r, 0.5), paint(GOLD, 1.8).outline(0.5));
        };
        let open = self.open();
        let (jx, jy) = (hx + 1.5, hy + 3.4);
        let (jex, jey) = self.jaw();
        let (ux, uy) = (hx + 9.2, hy + 1.6);
        horn(&mut p, (hx + 1.0, hy - 4.0), (hx - 4.0, hy - 9.0), 1.4);
        let jaw = if open > 0.1 {
            paint(SKIN, 2.4).outline(0.7).lighter(-0.12)
        } else {
            paint(SKIN, 2.4).outline(0.4).lighter(0.05)
        };
        p.shape(limb((jx, jy), (jex, jey), 2.7, 1.5), jaw);
        if open > 0.1 {
            let mouth = [
                (jx + 1.0, jy - 1.4),
                (ux, uy + 1.6),
                (jex - 0.4, jey - 1.2),
                (jx + 2.0, jy + 0.8),
            ];
            p.shape(corners(&mouth), paint(MOUTH, 2.0).outline(0.0));
            p.line(
                (jx + 5.0, mix(jy, jey, 0.42) - 0.4),
                (jex - 2.0, jey - 2.0),
                MOUTH.0 + 2,
            );
        }
        let head = grown(
            2.6,
            grown(
                2.6,
                oval((hx, hy), (7.2, 5.8)),
                limb((hx + 3.0, hy + 0.4), (ux - 1.6, uy), 4.2, 2.5),
            ),
            oval((ux - 1.2, uy - 2.1), (1.7, 1.3)),
        );
        p.shape(head, paint(SKIN, 6.0).outline(0.85).lighter(0.03).lit(roar));
        horn(&mut p, (hx - 2.6, hy - 3.8), (hx - 10.6, hy - 7.4), 1.9);
        p.dot(ux - 0.4, uy - 1.8, SKIN.0);

        let eye = ((hx + 2.0 + 0.5).floor(), (hy - 1.2 + 0.5).floor());
        let mut dots = |at: &[P], color: u8| {
            for (x, y) in at {
                p.dot(eye.0 + x, eye.1 + y, color);
            }
        };
        if w < 0.5 || t % 3.8 < 0.12 {
            dots(&[(-1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (2.0, 0.0)], INK);
        } else {
            for y in [-1.0, 0.0, 1.0] {
                dots(&[(0.0, y), (1.0, y)], INK);
            }
            dots(&[(0.0, -1.0)], WHITE);
        }

        // Its fire, which doesn't reach the graph beside it.
        if roar > 0.03 && open > 0.3 {
            let far = 1.8 + 6.0 * roar;
            let size = 1.3 + 2.4 * roar;
            let (fx, fy) = ((ux + jex) / 2.0 + 1.0, (uy + jey) / 2.0 + 0.6);
            let sparks: [Spark; 20] = std::array::from_fn(|i| {
                let n = i as f32;
                let a = (self.fire + n / 20.0 + (n * 7.3 + 1.0).sin() * 0.03 + 10.0).fract();
                (
                    fx + a * far + (t * 9.0 + n * 2.4).sin() * 0.6 * a,
                    fy + 0.06 * a * far + (t * 7.0 + n * 1.9).cos() * 3.0 * a - a * a * 3.0,
                    size * ((a * 1.7 + 0.18).min(1.0) * 2.5).sin() * (1.0 - a * 0.55),
                    a,
                )
            });
            p.sparks(&sparks, H, |e, c| {
                let k = (c / e * 0.95 + e * 0.012 - 0.12).clamp(0.0, 0.99);
                (e > 0.42).then_some(FIRE.0 + (k * 5.0) as u8)
            });
        }
        // It snores.
        if w < 0.3 {
            for i in 0..3 {
                let a = (t * 0.35 + i as f32 / 3.0).fract();
                let x = 82.0 + a * 7.0 + (t * 2.0 + i as f32 * 2.0).sin() * 1.2;
                let (x, y) = ((x + 0.5).floor(), (24.0 - a * 17.0 + 0.5).floor());
                let s = if a < 0.35 { 2 } else { 3 };
                let color = if a > 0.75 { SNORE_FAINT } else { SNORE };
                for k in 0..=s {
                    let k = k as f32;
                    let s = s as f32;
                    p.dot(x + k, y, color);
                    p.dot(x + k, y + s, color);
                    p.dot(x + s - k, y + k, color);
                }
            }
        }
        p
    }
}

/// How it moves with the card's `load`, 0 to 1. `hot` is whether the card has to slow down.
pub fn pose(load: impl Fn() -> f32 + 'static, hot: impl Fn() -> bool + 'static) -> Signal<Pose> {
    let load = memo(load);
    let hot = memo(hot);
    // It is drawn less often only once it sleeps and what it did has left the graph.
    let lively = signal(true);
    let works = memo(move || load.get() > 0.05 || hot.get());
    effect(move || {
        if works.get() {
            lively.set(true);
        } else {
            set_timeout(Duration::from_secs(66), move || lively.set(false));
        }
    });
    let quick = clock_at(12, move || lively.get());
    let slow = clock_at(4, move || !lively.get());
    let pose = signal(Pose::default());
    effect(move || {
        let clock = if lively.get() {
            quick.get()
        } else {
            slow.get()
        };
        let (load, hot) = untrack(|| (load.get(), f32::from(hot.get())));
        pose.update(|p| p.step(clock, load, hot));
    });
    pose
}

/// The dragon, in a box of `WIDE` by `TALL`.
pub fn dragon(pose: Signal<Pose>) -> Div {
    let id = crate::ui::shader_id();
    let colors = std::array::from_fn(|i| {
        let part = |shift: u32| ((COLORS[i] >> shift) & 0xff) as f32 / 255.0;
        if i == 0 {
            [0.0; 4]
        } else {
            [part(16), part(8), part(0), 1.0]
        }
    });
    div().w(WIDE).h(TALL).flex_none().fill(move || {
        DRAGON.params(DragonParams {
            cells: pose.with(Pose::draw).packed(),
            colors,
            id,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(load: f32, hot: f32) -> Picture {
        let mut pose = Pose::default();
        for i in 0..30 {
            pose.step(i as f32 / 12.0, load, hot);
        }
        pose.draw()
    }

    fn has(p: &Picture, ramp: Ramp) -> usize {
        let of = ramp.0..ramp.0 + ramp.1;
        p.cells.iter().filter(|c| of.contains(c)).count()
    }

    #[test]
    fn it_only_burns_when_there_is_a_reason() {
        let (asleep, busy, most) = (at(0.0, 0.0), at(0.55, 0.0), at(1.0, 1.0));
        assert_eq!(has(&asleep, MOUTH), 0);
        assert!(has(&asleep, Ramp(SNORE, 1)) > 5);
        // More fire with more to do, and flames only when it is too much.
        assert_eq!(has(&asleep, FIRE), 0);
        assert!(has(&busy, FIRE) > 8);
        assert!(has(&most, FIRE) > has(&busy, FIRE));
        assert_eq!(has(&busy, FLAME), 0);
        assert!(has(&most, FLAME) > 200);
        // Awake it looks at you.
        assert_eq!(has(&busy, Ramp(INK, 1)), 5);
    }

    #[test]
    fn every_pixel_gets_to_the_shader() {
        let p = at(0.8, 1.0);
        let packed = p.packed();
        for (i, cell) in p.cells.iter().enumerate() {
            let four = packed[i / 16][i / 4 % 4] as u32;
            assert_eq!((four >> (i % 4 * 6) & 63) as u8, *cell);
            assert!((*cell as usize) < COLORS.len());
        }
    }

    #[test]
    fn it_never_jumps_when_the_load_does() {
        let mut pose = Pose::default();
        for i in 0..5000 {
            pose.step(i as f32 / 12.0, 0.2, 0.0);
        }
        let before = pose.wings;
        pose.step(5000.0 / 12.0, 1.0, 0.0);
        assert!(pose.wings - before < 1.0);
    }

    #[test]
    fn the_shader_compiles() {
        anti_webui::wgpu::check_shader(&DRAGON).unwrap();
    }
}
