//! How the light behind the player looks and when it pulses, as set in the player lab.
//!
//! `assets/player-light.txt` is a settings text copied from the lab, unchanged: pasting another one
//! there and building again is all it takes for another look. The pulse is the lab's `pulse.js`.

use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

pub static LOOK: LazyLock<Look> = LazyLock::new(|| {
    Look::parse(include_str!("../assets/player-light.txt")).expect("assets/player-light.txt")
});

/// Without a beat, and in silence.
pub const REST: f32 = 0.3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Follows {
    /// How loud each part of the sound is.
    Level,
    /// Every drum or new note.
    Hits,
    /// The rhythm: the next beat is known before it comes.
    Tempo,
}

/// The settings, with the names they have in the lab.
#[derive(Clone, Debug)]
pub struct Look {
    pub follow: Follows,
    pub fps: u32,
    pub soft: f32,
    pub size: f32,
    pub speed: f32,
    pub strength: f32,
    pub lights: f32,
    pub pulse: f32,
    pub glow: f32,
    pub grow: f32,
    pub attack: f32,
    pub release: f32,
    pub own: f32,
    pub travel: f32,
    pub quiet: f32,
    pub share: [f32; 4],
    pub life: f32,
    pub drift: f32,
    pub vary: f32,
    pub stretch: f32,
    pub uneven: f32,
    pub bright: f32,
    pub density: f32,
    pub text: f32,
    pub blend: f32,
    pub grain: f32,
    /// How many ms the light comes after the sound is heard here, less than 0 for sooner.
    speakers: f32,
    headphones: f32,
}

impl Look {
    fn parse(text: &str) -> Result<Self, String> {
        let got: HashMap<&str, &str> = text
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim(), v.trim()))
            .collect();
        let word = |k: &str| got.get(k).copied().ok_or(format!("`{k}` is missing"));
        let n = |k: &str| {
            let v = word(k)?.trim_end_matches("ms").trim();
            v.parse::<f32>()
                .map_err(|_| format!("`{k}` is not a number: {v}"))
        };
        if word("kind")? != "lamps" {
            return Err("only the kind `lamps` is built in".into());
        }
        // The lab's main slider for the pulse works on four of them.
        let amount = n("amount")?;
        Ok(Self {
            follow: match word("follow")? {
                "level" => Follows::Level,
                "hits" => Follows::Hits,
                "tempo" => Follows::Tempo,
                other => return Err(format!("unknown `follow`: {other}")),
            },
            fps: n("fps")? as u32,
            soft: n("soft")?,
            size: n("size")?,
            speed: n("speed")?,
            strength: n("strength")?,
            lights: n("lights")?,
            pulse: n("pulse")? * amount,
            glow: (n("glow")? * amount).min(1.0),
            grow: n("grow")? * amount,
            attack: n("attack")?,
            release: n("release")?,
            own: n("own")?,
            travel: n("travel")?,
            quiet: n("quiet")?,
            share: [n("share0")?, n("share1")?, n("share2")?, n("share3")?],
            life: n("life")?,
            drift: n("drift")?,
            vary: n("vary")?,
            stretch: n("stretch")?,
            uneven: n("uneven")?,
            bright: n("bright")? + n("pulse")? * REST * (1.0 - amount),
            density: n("density")?,
            text: n("text")?,
            blend: n("blend")?,
            grain: n("grain")?,
            speakers: n("speakers")?,
            headphones: n("headphones")?,
        })
    }

    /// The delay for what the sound comes out of. Bluetooth plays later than it is heard here.
    pub fn delay(&self, sink: &str) -> f32 {
        if sink.starts_with("bluez") {
            self.headphones
        } else {
            self.speakers
        }
    }
}

static PULSE: LazyLock<Mutex<(Pulse, Instant, Instant)>> =
    LazyLock::new(|| Mutex::new((Pulse::new(), Instant::now(), Instant::now())));

/// The strengths of the four parts of the sound, as they are, 60 times a second.
pub fn hear(raw: [f32; 4]) {
    let mut p = PULSE.lock().unwrap();
    p.0.hear(raw.map(f64::from), &LOOK);
    p.1 = Instant::now();
}

/// Nothing plays any more.
pub fn quiet() {
    PULSE.lock().unwrap().0.quiet();
}

/// How strong the pulse is now: four numbers from 0 to 1. All lights share it.
pub fn show(delay: f32) -> [f32; 4] {
    let mut p = PULSE.lock().unwrap();
    let now = Instant::now();
    let dt = now.duration_since(p.2).as_secs_f64();
    p.2 = now;
    // The sound comes in small heaps, and the beat goes on between them.
    let since = now.duration_since(p.1).as_secs_f64().min(0.05);
    p.0.show(dt, since, f64::from(delay), &LOOK)
        .map(|v| v as f32)
}

const HZ: f64 = 60.0;
/// Eight seconds of beginnings.
const KEEP: usize = 480;
const LAGS: usize = 260;

/// From the sound to the pulse. A pulse starts when something begins, a drum or a new note, and dies
/// away by itself; and once the beat is regular, the next one is known before it comes.
///
/// The last of five numbers is always for all parts of the sound together, by their share.
struct Pulse {
    top: [f64; 4],
    old: VecDeque<[f64; 4]>,
    mean: [f64; 5],
    dev: [f64; 5],
    env: [f64; 5],
    aim: [f64; 5],
    /// When each began last.
    last: [f64; 5],
    prev: [f64; 5],
    flux: [f64; KEEP],
    n: usize,
    t: f64,
    /// The time between two beats, when the next one is, and how sure that is.
    period: f64,
    next: f64,
    sure: f64,
    power: f64,
    shape: f64,
    k: f64,
    shown: VecDeque<(f64, [f64; 4])>,
    out: [f64; 4],
}

/// As the lab rounds: halves go up.
fn whole(x: f64) -> f64 {
    (x + 0.5).floor()
}

impl Pulse {
    fn new() -> Self {
        Self {
            top: [1e-3; 4],
            old: VecDeque::new(),
            mean: [0.0; 5],
            dev: [0.05; 5],
            env: [0.0; 5],
            aim: [0.0; 5],
            last: [-9.0; 5],
            prev: [0.0; 5],
            flux: [0.0; KEEP],
            n: 0,
            t: 0.0,
            period: 0.0,
            next: 0.0,
            sure: 0.0,
            power: 0.5,
            shape: 0.0,
            k: 0.0,
            shown: VecDeque::new(),
            out: [0.2; 4],
        }
    }

    fn quiet(&mut self) {
        self.old.clear();
        self.n = 0;
        self.sure = 0.0;
        self.aim = [0.0; 5];
        self.prev = [0.0; 5];
    }

    /// One step of 1/60 s.
    fn hear(&mut self, raw: [f64; 4], s: &Look) {
        self.t += 1.0 / HZ;
        // How much louder each part got, against its loudest lately. Nearly the plain strength: on
        // the ear's own scale a soft bass note between the drums counts as much as the drum.
        let most = raw.iter().copied().fold(0.0, f64::max);
        let l: [f64; 4] = std::array::from_fn(|i| {
            self.top[i] = (self.top[i] * 0.9985)
                .max(raw[i])
                .max(0.0012)
                .max(most * 0.02);
            (raw[i] / self.top[i]).powf(0.9)
        });
        self.old.push_front(l);
        self.old.truncate(5);
        let mut up = [0.0; 5];
        if self.old.len() >= 4 {
            for i in 0..4 {
                let was = self.old.iter().skip(2).map(|o| o[i]).fold(0.0, f64::max);
                up[i] = (l[i] - was).max(0.0);
            }
        }
        let share = s.share.map(f64::from);
        let all = up.iter().zip(share).map(|(u, w)| u * w).sum::<f64>();
        up[4] = all / share.iter().sum::<f64>().max(0.01);
        for (i, v) in up.into_iter().enumerate() {
            let line = self.mean[i] + 1.3 * self.dev[i] + 0.05;
            let strong = (0.35 + (v - line) * 1.4).min(1.0);
            if v > line && v >= self.prev[i] && self.t - self.last[i] > 0.17 {
                self.aim[i] = strong;
                self.last[i] = self.t;
            } else if v > line && self.t - self.last[i] < 0.06 {
                self.aim[i] = self.aim[i].max(strong);
            }
            self.mean[i] += (v - self.mean[i]) * 0.012;
            self.dev[i] += ((v - self.mean[i]).abs() - self.dev[i]) * 0.012;
            self.prev[i] = v;
        }
        self.flux[self.n % KEEP] = up[4];
        self.n += 1;
        if s.follow == Follows::Tempo && self.n % 15 == 0 && self.n > 180 {
            self.find();
        }
    }

    /// The tempo, and when the next beat is, from the last 8 seconds of beginnings.
    fn find(&mut self) {
        let len = self.n.min(KEEP);
        let mut f: Vec<f64> = (0..len)
            .map(|i| self.flux[(self.n - len + i) % KEEP])
            .collect();
        let mean = f.iter().sum::<f64>() / len as f64;
        f.iter_mut().for_each(|v| *v = (*v - mean).max(0.0));
        let zero = 1e-6 + f.iter().map(|v| v * v).sum::<f64>();
        let mut alike = [0.0; LAGS];
        for lag in 15..LAGS.min(len) {
            let a: f64 = f[lag..].iter().zip(&f).map(|(a, b)| a * b).sum();
            alike[lag] = a / zero * len as f64 / (len - lag) as f64;
        }
        let at = |x: f64| {
            let i = x as usize;
            if i + 1 < LAGS {
                alike[i] + (alike[i + 1] - alike[i]) * (x - i as f64)
            } else {
                0.0
            }
        };
        let (mut best, mut lag) = (0.0, 0.0);
        for step in 0..=400 {
            let p = 20.0 + step as f64 * 0.1;
            let near = at(p).max(at(p - 0.6)).max(at(p + 0.6));
            let usual = (-0.5 * ((p / 30.0).log2() / 0.9).powi(2)).exp();
            let held = self.period > 0.0 && (p / HZ / self.period - 1.0).abs() < 0.04;
            let v = (near + at(2.0 * p) + at(3.0 * p) + at(4.0 * p)) / 4.0
                * usual
                * if held { 1.15 } else { 1.0 };
            if v > best {
                (best, lag) = (v, p);
            }
        }
        if lag == 0.0 {
            return;
        }
        // Where in the beat the beginnings are, the later ones counting more.
        let (mut top, mut phase, mut sum) = (0.0, 0.0, 1e-6);
        let end = len as f64 - 1.0;
        let mut q = 0.0;
        while q < lag {
            let (mut v, mut weight, mut x) = (0.0, 1.0, end - q);
            while x > 0.0 {
                let i = x as usize;
                v += (f[i] + (f[(i + 1).min(len - 1)] - f[i]) * (x - i as f64)) * weight;
                weight *= 0.9;
                x -= lag;
            }
            sum += v;
            if v > top {
                (top, phase) = (v, q);
            }
            q += 0.5;
        }
        let clear = ((best - 0.16) / 0.3).clamp(0.0, 1.0)
            * ((top / (sum / (lag * 2.0)) - 2.5) / 4.0).clamp(0.0, 1.0);
        self.sure += (clear - self.sure) * 0.3;
        let period = lag / HZ;
        let next = self.t - phase / HZ + period;
        if self.period > 0.0 && (period / self.period - 1.0).abs() < 0.04 {
            self.period += (period - self.period) * 0.25;
            let mut off = next - self.next;
            off -= whole(off / self.period) * self.period;
            self.next += off * if off.abs() > 0.12 { 1.0 } else { 0.3 };
        } else {
            self.period = period;
            self.next = next;
            self.sure *= 0.5;
        }
    }

    /// The numbers for a picture, `dt` after the last and `since` after the sound was heard.
    fn show(&mut self, dt: f64, since: f64, delay: f64, s: &Look) -> [f64; 4] {
        // Another light has just asked.
        if dt < 0.001 {
            return self.out;
        }
        let now = self.now(dt, since, (-delay).max(0.0) / 1000.0, s);
        self.out = now;
        if delay <= 0.0 {
            self.shown.clear();
            return now;
        }
        self.shown.push_front((dt, now));
        self.shown.truncate(90);
        let (mut i, mut left) = (0, delay / 1000.0);
        while i + 1 < self.shown.len() && left > self.shown[i].0 {
            left -= self.shown[i].0;
            i += 1;
        }
        let (every, a) = self.shown[i];
        let b = self.shown[(i + 1).min(self.shown.len() - 1)].1;
        let k = (left / every).min(1.0);
        self.out = std::array::from_fn(|j| a[j] + (b[j] - a[j]) * k);
        self.out
    }

    fn now(&mut self, dt: f64, since: f64, ahead: f64, s: &Look) -> [f64; 4] {
        let (attack, release) = (f64::from(s.attack), f64::from(s.release));
        let (up, down) = (1.0 - (-attack * 2.2 * dt).exp(), (-release * dt).exp());
        for i in 0..5 {
            if self.aim[i] > self.env[i] {
                self.env[i] += (self.aim[i] - self.env[i]) * up;
                if self.aim[i] - self.env[i] < 0.12 {
                    self.aim[i] = 0.0;
                }
            } else {
                self.aim[i] = 0.0;
                self.env[i] *= down;
            }
        }
        let mut out = self.env;
        if s.follow == Follows::Tempo && self.period > 0.0 {
            let t = self.t + since;
            while self.next < t - self.period / 2.0 {
                self.next += self.period;
            }
            // The light is brightest `ahead` before the beat is heard here, to be seen just with it.
            let mut to = t + ahead - self.next;
            to -= whole(to / self.period) * self.period;
            // It dies away until `rise` before the next one, and climbs from where it is then.
            let rise = (1.44 / attack).clamp(0.04, 0.2);
            let rest = (-(self.period - rise) * release).exp();
            let want = if to >= 0.0 {
                (-to * release).exp()
            } else if to < -rise {
                (-(to + self.period) * release).exp()
            } else {
                rest + (1.0 - rest) * (0.5 + 0.5 * (std::f64::consts::PI * to / rise).cos())
            };
            // Finding the beat anew must not show as a jump: never faster than a normal rise.
            let most = 1.62 / rise * dt;
            self.shape += (want - self.shape).clamp(-most, most);
            let lately = t - self.last[4];
            if lately < 0.05 {
                self.power += (self.aim[4].max(self.env[4]) - self.power) * 0.2;
            }
            let alive = (1.6 - lately / (self.period * 2.0)).clamp(0.0, 1.0);
            self.k += (self.sure * alive - self.k) * (1.0 - (-4.0 * dt).exp());
            let beat = self.shape * (self.power * 1.1).min(1.0);
            for (i, e) in out.iter_mut().enumerate() {
                let k = self.k * if i == 4 || i == 0 { 1.0 } else { 0.6 };
                *e = *e * (1.0 - k) + beat * k;
            }
        }
        // The shader's bass carries what all share.
        [out[4].max(out[0] * 0.6), out[1], out[2], out[3]].map(|v| 0.2 + 0.8 * v.min(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_text_is_understood() {
        let l = &*LOOK;
        assert!(l.fps == 30 || l.fps == 60);
        assert!((1.0..=10.0).contains(&l.lights));
        assert_eq!(
            l.delay("alsa_output.pci-0000_65_00.6.analog-stereo"),
            l.speakers
        );
        assert_eq!(l.delay("bluez_output.AC_80_0A_00_00_00.1"), l.headphones);
        assert!(Look::parse("kind = veil").is_err());
        let half =
            include_str!("../assets/player-light.txt").replace("amount = 1\n", "amount = 0.5\n");
        assert!((Look::parse(&half).unwrap().pulse - l.pulse / 2.0).abs() < 1e-6);
    }

    /// A drum every half second for 20 s, and when the light is brightest against it, in ms.
    fn brightest_after_the_drum(delay: f64) -> f64 {
        let mut p = Pulse::new();
        let mut look = LOOK.clone();
        look.follow = Follows::Tempo;
        let (mut sum, mut n, mut top) = (0.0, 0.0, (0.0, 0.0));
        for i in 0..1200usize {
            let loud = 0.3 * (-((i % 30) as f64) / 5.0).exp();
            p.hear([0.02 + loud, 0.01, 0.01 + loud * 0.2, 0.005], &look);
            let v = p.show(1.0 / HZ, 0.0, delay, &look)[0];
            // Half a beat to each side of the drum.
            let at = ((i + 15) % 30) as f64 - 15.0;
            if at == -15.0 {
                if i > 720 {
                    sum += top.1;
                    n += 1.0;
                }
                top = (0.0, 0.0);
            }
            if v > top.0 {
                top = (v, at / HZ * 1000.0);
            }
        }
        assert!((p.period - 0.5).abs() < 0.01, "a beat every {} s", p.period);
        assert!(p.sure > 0.6, "sure {}", p.sure);
        sum / n
    }

    #[test]
    fn the_light_knows_the_beat_and_when_to_come() {
        let with = brightest_after_the_drum(0.0);
        let sooner = brightest_after_the_drum(-60.0);
        let later = brightest_after_the_drum(120.0);
        assert!((with - sooner - 60.0).abs() < 20.0, "{with} and {sooner}");
        assert!((later - with - 120.0).abs() < 20.0, "{with} and {later}");
    }

    #[test]
    fn it_comes_to_rest_without_sound() {
        let mut p = Pulse::new();
        for i in 0..1200usize {
            let loud = if i < 600 && i % 30 < 3 { 0.3 } else { 0.0 };
            p.hear([loud, 0.0, 0.0, 0.0], &LOOK);
            p.show(1.0 / HZ, 0.0, 0.0, &LOOK);
        }
        assert!(p.show(1.0 / HZ, 0.0, 0.0, &LOOK)[0] < 0.25);
    }
}
