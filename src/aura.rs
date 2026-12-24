//! The colors of a cover, and the soft clouds of them that move behind the player with the music.

use crate::live_activities::ensure_contrast;
use crate::player_light::{self, Follows, LOOK, REST};
use anti_webui::core::images::decode_bitmap;
use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::time::Duration;

/// White text on the clouds needs them no lighter than this (relative luminance).
const LIGHTEST: f32 = 0.135;
/// How long the glows take to come to rest after a pause.
const SETTLE: Duration = Duration::from_millis(2300);

#[derive(ShaderParams, Clone, Copy)]
struct AuraParams {
    colors: [[f32; 4]; 4],
    /// The pulse now, and at every 1/30 s before.
    past: [[f32; 4]; PAST],
    share: [f32; 4],
    time: f32,
    level: f32,
    fade: f32,
    lights: f32,
    size: f32,
    vary: f32,
    grow: f32,
    bright: f32,
    pulse: f32,
    own: f32,
    travel: f32,
    life: f32,
    drift: f32,
    soft: f32,
    uneven: f32,
    stretch: f32,
    strength: f32,
    blend: f32,
    text: f32,
    grain: f32,
    density: f32,
    glow: f32,
}

const PAST: usize = 16;

static AURA: Shader<AuraParams> = Shader::new(
    "live-aura",
    concat!(
        include_str!("shaders/light_common.wgsl"),
        "\n",
        include_str!("shaders/light_lamps.wgsl")
    ),
);

#[derive(ShaderParams, Clone, Copy)]
struct GlowParams {
    colors: [[f32; 4]; 4],
    at: [f32; 2],
    reach: [f32; 2],
    strength: f32,
    across: f32,
}

static GLOW: Shader<GlowParams> = Shader::new("live-glow", include_str!("shaders/glow.wgsl"));

pub fn preload() {
    AURA.preload();
    GLOW.preload();
}

fn channels(c: Color) -> [f32; 4] {
    [c.r, c.g, c.b, 1.0]
}

/// A still, faint light in a corner of the glass.
pub fn glow(colors: [Color; 4]) -> Div {
    still(GlowParams {
        colors: colors.map(channels),
        at: [0.0, 0.0],
        // Wider than tall.
        reach: [250.0, 167.0],
        strength: 0.26,
        across: 0.0,
    })
}

/// The light that falls into a pill at its left end, from a bit up. Where it comes from is outside
/// of the pill, so no brightest spot is seen in it.
pub fn pill_glow(colors: [Color; 4]) -> Div {
    still(GlowParams {
        colors: colors.map(channels),
        at: [-16.0, 3.0],
        reach: [70.0, 58.0],
        strength: 0.88,
        across: 44.0,
    })
}

fn still(params: GlowParams) -> Div {
    div()
        .absolute()
        .inset(0.0)
        .pointer_events_none()
        .fill(move || GLOW.params(params))
}

/// What the player takes from a cover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverColors {
    /// Dark enough for white text.
    pub clouds: [Color; 4],
    /// Light enough to be seen on the dark pill.
    pub accent: Color,
}

impl CoverColors {
    /// Shades of one color, for what has no cover.
    pub fn of(c: Color) -> Self {
        let [r, g, b] = [c.r, c.g, c.b];
        Self::from_picks([
            [r, g, b],
            [g * 0.5 + r * 0.5, b, r],
            [r * 0.6, g * 0.6, b * 0.6],
            [b, r * 0.6 + g * 0.4, g],
        ])
    }

    fn from_picks(picks: [[f32; 3]; 4]) -> Self {
        let main = picks
            .iter()
            .copied()
            .max_by(|a, b| colorful(*a).total_cmp(&colorful(*b)))
            .unwrap_or([1.0; 3]);
        Self {
            clouds: picks.map(|p| color(darkened(p))),
            accent: ensure_contrast(color(main)),
        }
    }
}

fn color([r, g, b]: [f32; 3]) -> Color {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    rgb((byte(r) << 16) | (byte(g) << 8) | byte(b))
}

/// How far from gray it is, with what is nearly black counting less.
fn colorful([r, g, b]: [f32; 3]) -> f32 {
    r.max(g).max(b) - r.min(g).min(b)
}

fn luminance([r, g, b]: [f32; 3]) -> f32 {
    let l = |v: f32| {
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * l(r) + 0.7152 * l(g) + 0.0722 * l(b)
}

fn darkened(mut c: [f32; 3]) -> [f32; 3] {
    while luminance(c) > LIGHTEST {
        c = c.map(|v| v * 0.94);
    }
    c
}

/// Four colors of premultiplied RGBA pixels that cover much of the picture and differ.
fn picks(pixels: &[u8]) -> [[f32; 3]; 4] {
    #[derive(Clone, Copy, Default)]
    struct Bin {
        n: f32,
        sum: [f32; 3],
    }
    let mut bins = vec![Bin::default(); 4096];
    for p in pixels.chunks_exact(4).filter(|p| p[3] > 127) {
        let a = p[3] as f32 / 255.0;
        let c = [p[0], p[1], p[2]].map(|v| (v as f32 / 255.0 / a).min(1.0));
        let i = c
            .iter()
            .fold(0usize, |i, v| (i << 4) | ((v * 15.99) as usize).min(15));
        bins[i].n += 1.0;
        for (s, v) in bins[i].sum.iter_mut().zip(c) {
            *s += v;
        }
    }
    let colors: Vec<([f32; 3], f32)> = bins
        .iter()
        .filter(|b| b.n > 0.0)
        .map(|b| {
            let c = b.sum.map(|s| s / b.n);
            (c, b.n.sqrt() * (0.12 + colorful(c)))
        })
        .collect();
    let mut out: Vec<[f32; 3]> = Vec::new();
    while out.len() < 4 {
        let next = colors
            .iter()
            .map(|(c, w)| {
                let apart = out
                    .iter()
                    .map(|o| {
                        o.iter()
                            .zip(c)
                            .map(|(a, b)| (a - b).powi(2))
                            .sum::<f32>()
                            .sqrt()
                    })
                    .fold(1.0, f32::min);
                (c, w * (apart / 0.35).min(1.0))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        match next {
            Some((c, w)) if w > 0.02 => out.push(*c),
            // Of one color: shades of what there is.
            _ => {
                let c = out.first().copied().unwrap_or([0.35, 0.4, 0.5]);
                out.push(c.map(|v| v * (1.0 - 0.22 * out.len() as f32)));
            }
        }
    }
    [out[0], out[1], out[2], out[3]]
}

fn colors_of(source: &ImageSource) -> Option<CoverColors> {
    let bitmap = decode_bitmap(source.clone(), (32, 32)).ok()?;
    let mut found = None;
    bitmap.with_levels(|_, (w, h), pixels| {
        // The smallest that still has something to choose from.
        if found.is_none() || w.min(h) >= 24 {
            found = Some(CoverColors::from_picks(picks(pixels)));
        }
    });
    found
}

/// The colors of what `art` shows, those of `fallback` until they are known. They come from a
/// thread of their own and are kept for the covers seen lately.
pub fn cover_colors(
    art: Signal<Option<ImageSource>>,
    fallback: impl Fn() -> Color + 'static,
) -> Memo<CoverColors> {
    thread_local! {
        static SEEN: RefCell<Vec<(ImageSource, CoverColors)>> = const { RefCell::new(Vec::new()) };
    }
    let found: Signal<Option<CoverColors>> = signal(None);
    effect(move || {
        let Some(source) = art.get() else {
            found.set(None);
            return;
        };
        let seen = SEEN.with(|s| s.borrow().iter().find(|(k, _)| *k == source).map(|x| x.1));
        if seen.is_some() {
            found.set(seen);
            return;
        }
        let asked = source.clone();
        task(move || colors_of(&asked)).then(move |colors| {
            if let Some(c) = colors {
                SEEN.with(|s| {
                    let mut s = s.borrow_mut();
                    s.insert(0, (source, c));
                    s.truncate(8);
                });
            }
            if found.is_alive() {
                found.set(colors);
            }
        });
    });
    memo(move || found.get().unwrap_or_else(|| CoverColors::of(fallback())))
}

#[derive(Clone, PartialEq)]
struct Moment {
    time: f32,
    beat: [Beat; 4],
    /// The pulse of the last pictures and how long each was, the newest first.
    shown: VecDeque<(f32, [f32; 4])>,
}

impl Moment {
    /// The pulse now and at every 1/30 s before, for light that spreads from the cover.
    fn past(&self) -> [[f32; 4]; PAST] {
        let (mut i, mut t) = (0, 0.0);
        std::array::from_fn(|k| {
            while i + 1 < self.shown.len() && t + self.shown[i].0 < k as f32 / 30.0 - 1e-6 {
                t += self.shown[i].0;
                i += 1;
            }
            self.shown.get(i).map_or([REST; 4], |s| s.1)
        })
    }
}

/// How strong a part of the sound is against how it usually is: music is loud all the time, and
/// only what stands out of that is felt as its beat.
#[derive(Clone, Copy, PartialEq)]
struct Beat {
    usual: f32,
    /// How far it usually goes from there.
    spread: f32,
    now: f32,
}

impl Beat {
    const fn new() -> Self {
        Self {
            usual: 0.5,
            spread: 0.15,
            now: REST,
        }
    }

    fn step(&mut self, heard: f32, dt: f32) {
        let near = |rate: f32| 1.0 - (-rate * dt).exp();
        self.usual += (heard - self.usual) * near(1.1);
        self.spread += ((heard - self.usual).abs() - self.spread) * near(0.8);
        let to = (REST + (heard - self.usual) / (2.0 * self.spread + LOOK.quiet)).clamp(0.0, 1.0);
        // It comes softly and dies away slower.
        self.now += (to - self.now)
            * near(if to > self.now {
                LOOK.attack
            } else {
                LOOK.release
            });
    }
}

/// Whether the glows stand still to save power: a charger that is plugged in is there to be used.
fn saves_power(profile: &str, on_battery: bool) -> bool {
    profile == "power-saver" && on_battery
}

/// The glows, filling what they are put in. They move only while `playing` and a moment longer, and
/// not on the power-saver profile without the charger. `among_rows` has them fade out above and
/// below.
pub fn clouds(colors: Memo<CoverColors>, playing: Memo<bool>, among_rows: bool) -> Div {
    let profiles = power_profiles();
    let power = battery();
    let settling = signal(false);
    effect(move || {
        if playing.get() {
            settling.set(true);
        } else {
            // Cancelled with this run, so by it playing again.
            set_timeout(SETTLE, move || settling.set(false));
        }
    });
    let tick = crate::ui::clock_at(LOOK.fps, move || {
        (playing.get() || settling.get()) && !saves_power(&profiles.active(), power.on_battery())
    });
    let bands = crate::spectrum::bands();
    let sound = audio();
    let delay = memo(move || LOOK.delay(&sound.default_sink().map_or(String::new(), |s| s.name)));
    let now = signal(Moment {
        // Not the same lights in the same places each time it is opened.
        time: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(11.0, |t| (t.as_millis() % 900_000) as f32 / 1000.0),
        beat: [Beat::new(); 4],
        shown: VecDeque::new(),
    });
    let last = Cell::new(0.0f32);
    let pace = Cell::new(untrack(|| playing.get()) as u8 as f32);
    effect(move || {
        let t = tick.get();
        let dt = t - last.replace(t);
        // A clock that starts again starts from 0: the clouds go on from where they are.
        if !(0.0..0.5).contains(&dt) || t == 0.0 {
            return;
        }
        let (heard, on) = untrack(|| (bands.get(), playing.get()));
        let to = on as u8 as f32;
        pace.set(pace.get() + (to - pace.get()) * (1.0 - (-1.9 * dt).exp()));
        now.update(|m| {
            m.time += dt * pace.get() * LOOK.speed;
            let pulse = if LOOK.follow == Follows::Level {
                for (b, h) in m.beat.iter_mut().zip(heard) {
                    b.step(h, dt);
                }
                m.beat.map(|b| b.now)
            } else {
                player_light::show(untrack(|| delay.get()))
            };
            m.shown.push_front((dt, pulse));
            m.shown.truncate(2 * PAST);
        });
    });
    let shades: [Animated<Color>; 4] = std::array::from_fn(|i| {
        follow(
            move || colors.get().clouds[i],
            Transition::ms(900).ease_out(),
        )
    });
    let level = follow(
        move || if playing.get() { 1.0f32 } else { 0.72 },
        Transition::ms(2000).ease_out(),
    );
    div()
        .absolute()
        .inset(0.0)
        .pointer_events_none()
        .fill(move || {
            let (time, past) = now.with(|m| (m.time, m.past()));
            let l = &*LOOK;
            AURA.params(AuraParams {
                colors: shades.map(|s| channels(s.get())),
                past,
                share: l.share,
                time,
                level: level.get(),
                fade: if among_rows { 34.0 } else { 0.0 },
                lights: l.lights,
                size: l.size,
                vary: l.vary,
                grow: l.grow,
                bright: l.bright,
                pulse: l.pulse,
                own: l.own,
                travel: l.travel,
                life: l.life,
                drift: l.drift,
                soft: l.soft,
                uneven: l.uneven,
                stretch: l.stretch,
                strength: l.strength,
                blend: l.blend,
                text: l.text,
                grain: l.grain,
                density: l.density,
                glow: l.glow,
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_stands_still_only_to_save_the_battery() {
        assert!(saves_power("power-saver", true));
        assert!(!saves_power("power-saver", false));
        assert!(!saves_power("balanced", true) && !saves_power("", false));
    }

    #[test]
    fn the_shader_compiles() {
        anti_webui::wgpu::check_shader(&AURA).unwrap();
        anti_webui::wgpu::check_shader(&GLOW).unwrap();
    }

    #[test]
    fn white_text_is_readable_on_the_clouds_of_any_cover() {
        let covers: [&[u8]; 4] = [
            &[255, 255, 255, 255],
            &[255, 230, 0, 255, 0, 255, 255, 255, 255, 200, 200, 255],
            &[0, 0, 0, 255],
            &[],
        ];
        for px in covers {
            let c = CoverColors::from_picks(picks(px));
            for cloud in c.clouds {
                let l = luminance([cloud.r, cloud.g, cloud.b]);
                assert!(1.05 / (l + 0.05) >= 4.5, "{cloud:?} for {px:?}");
            }
            let a = c.accent;
            assert!(0.2126 * a.r + 0.7152 * a.g + 0.0722 * a.b > 0.3);
        }
    }

    #[test]
    fn a_cover_gives_the_colors_it_has() {
        let mut px = Vec::new();
        for _ in 0..40 {
            px.extend_from_slice(&[200, 20, 30, 255]);
        }
        for _ in 0..20 {
            px.extend_from_slice(&[20, 40, 210, 255]);
        }
        let p = picks(&px);
        assert!(p[0][0] > 0.7 && p[0][2] < 0.2, "{p:?}");
        assert!(p[1][2] > 0.7 && p[1][0] < 0.2, "{p:?}");
    }

    #[test]
    fn a_beat_is_felt_in_loud_music_too() {
        for (low, high) in [(0.1, 0.4), (0.65, 0.95)] {
            let mut b = Beat::new();
            let (mut least, mut most) = (1.0f32, 0.0f32);
            for i in 0..600 {
                b.step(if i % 15 < 4 { high } else { low }, 1.0 / 30.0);
                if i > 200 {
                    least = least.min(b.now);
                    most = most.max(b.now);
                }
            }
            assert!(most - least > 0.35, "{least} to {most}");
        }
        let mut b = Beat::new();
        (0..600).for_each(|_| b.step(0.0, 1.0 / 30.0));
        assert!((b.now - REST).abs() < 0.02);
    }
}
