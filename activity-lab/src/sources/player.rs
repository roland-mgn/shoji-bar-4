//! A music player of the lab's own, which the island's buttons control.

use crate::clean::{command, end};
use crate::engine::Ctx;
use crate::sources::spawn;
use anti_webui::app::headless::write_png;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zbus::blocking::connection::Builder;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

const PATH: &str = "/org/mpris/MediaPlayer2";

struct Song {
    title: &'static str,
    artist: &'static str,
    album: &'static str,
    secs: i64,
    /// Two colors of its cover.
    cover: [[u8; 3]; 2],
}

const SONGS: [Song; 3] = [
    Song { title: "Lighthouse Keeper", artist: "The Paper Boats", album: "Low Tide", secs: 214, cover: [[242, 120, 75], [38, 28, 92]] },
    Song { title: "Snow on the Tram Line", artist: "Ada Winter", album: "Terminus", secs: 187, cover: [[120, 214, 220], [18, 58, 92]] },
    Song { title: "Marmalade", artist: "Kitchen Radio", album: "Sunday", secs: 156, cover: [[250, 196, 60], [160, 40, 70]] },
];
const LONG: Song = Song {
    title: "Everything I Meant to Tell You Before the Last Train Left the Station (Live at the Old Observatory, Extended Version)",
    artist: "The Society for the Preservation of Very Long Band Names and Their Friends",
    album: "Long",
    secs: 734,
    cover: [[170, 220, 120], [20, 70, 60]],
};
const JAPANESE: Song = Song { title: "雨上がりの商店街", artist: "夕暮れ楽団", album: "帰り道", secs: 241, cover: [[255, 150, 170], [70, 40, 110]] };
const UNNAMED: Song = Song { title: "Recording 14", artist: "", album: "", secs: 95, cover: [[150, 150, 160], [40, 42, 50]] };

struct State {
    songs: Vec<(&'static Song, Option<PathBuf>)>,
    at: usize,
    playing: bool,
    /// Where it was, and when.
    position: (i64, Instant),
    volume: f64,
}

impl State {
    fn now(&self) -> i64 {
        let len = self.songs[self.at].0.secs * 1_000_000;
        let (p, t) = self.position;
        (if self.playing { p + t.elapsed().as_micros() as i64 } else { p }).clamp(0, len)
    }

    fn go(&mut self, to: i64) {
        self.position = (to, Instant::now());
    }

    fn play(&mut self, on: bool) {
        let now = self.now();
        self.playing = on;
        self.go(now);
    }

    fn skip(&mut self, by: isize) {
        let n = self.songs.len() as isize;
        self.at = (self.at as isize + by).rem_euclid(n) as usize;
        self.go(0);
    }

    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let (s, cover) = &self.songs[self.at];
        let mut out: HashMap<String, OwnedValue> = HashMap::new();
        let mut put = |k: &str, v: Value<'_>| {
            if let Ok(v) = v.try_to_owned() {
                out.insert(k.to_owned(), v);
            }
        };
        let track = format!("/activity_lab/{}", self.at);
        if let Ok(p) = ObjectPath::try_from(track.as_str()) {
            put("mpris:trackid", Value::from(p));
        }
        put("mpris:length", Value::from(s.secs * 1_000_000));
        put("xesam:title", Value::from(s.title));
        if !s.artist.is_empty() {
            put("xesam:artist", Value::from(vec![s.artist]));
            put("xesam:album", Value::from(s.album));
        }
        if let Some(c) = cover {
            put("mpris:artUrl", Value::from(format!("file://{}", c.display())));
        }
        out
    }
}

type Shared = Arc<Mutex<State>>;

struct Root;

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {}
    fn quit(&self) {}
    #[zbus(property)]
    fn can_quit(&self) -> bool { false }
    #[zbus(property)]
    fn can_raise(&self) -> bool { false }
    #[zbus(property)]
    fn has_track_list(&self) -> bool { false }
    #[zbus(property)]
    fn identity(&self) -> String { "Activity Lab".into() }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> { Vec::new() }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> { Vec::new() }
}

struct Player(Shared);

impl Player {
    async fn tell(&self, e: &SignalEmitter<'_>) {
        let _ = self.playback_status_changed(e).await;
        let _ = self.metadata_changed(e).await;
        let at = self.0.lock().unwrap().now();
        let _ = Self::seeked(e, at).await;
    }

    async fn change(&self, e: &SignalEmitter<'_>, f: impl FnOnce(&mut State)) {
        f(&mut self.0.lock().unwrap());
        self.tell(e).await;
    }
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    async fn next(&self, #[zbus(signal_emitter)] e: SignalEmitter<'_>) {
        self.change(&e, |s| s.skip(1)).await;
    }
    async fn previous(&self, #[zbus(signal_emitter)] e: SignalEmitter<'_>) {
        self.change(&e, |s| s.skip(-1)).await;
    }
    async fn play(&self, #[zbus(signal_emitter)] e: SignalEmitter<'_>) {
        self.change(&e, |s| s.play(true)).await;
    }
    async fn pause(&self, #[zbus(signal_emitter)] e: SignalEmitter<'_>) {
        self.change(&e, |s| s.play(false)).await;
    }
    async fn play_pause(&self, #[zbus(signal_emitter)] e: SignalEmitter<'_>) {
        self.change(&e, |s| s.play(!s.playing)).await;
    }
    async fn stop(&self, #[zbus(signal_emitter)] e: SignalEmitter<'_>) {
        self.change(&e, |s| {
            s.play(false);
            s.go(0);
        })
        .await;
    }
    async fn seek(&self, by: i64, #[zbus(signal_emitter)] e: SignalEmitter<'_>) {
        self.change(&e, |s| s.go((s.now() + by).max(0))).await;
    }
    async fn set_position(&self, _track: ObjectPath<'_>, to: i64, #[zbus(signal_emitter)] e: SignalEmitter<'_>) {
        self.change(&e, |s| s.go(to.max(0))).await;
    }
    fn open_uri(&self, _uri: String) {}

    #[zbus(signal)]
    async fn seeked(e: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> String {
        if self.0.lock().unwrap().playing { "Playing" } else { "Paused" }.into()
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        self.0.lock().unwrap().metadata()
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        self.0.lock().unwrap().now()
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.0.lock().unwrap().volume
    }
    #[zbus(property)]
    fn set_volume(&mut self, v: f64) {
        self.0.lock().unwrap().volume = v.clamp(0.0, 1.0);
    }
    #[zbus(property)]
    fn rate(&self) -> f64 { 1.0 }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 { 1.0 }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 { 1.0 }
    #[zbus(property)]
    fn can_go_next(&self) -> bool { self.0.lock().unwrap().songs.len() > 1 }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool { self.0.lock().unwrap().songs.len() > 1 }
    #[zbus(property)]
    fn can_play(&self) -> bool { true }
    #[zbus(property)]
    fn can_pause(&self) -> bool { true }
    #[zbus(property)]
    fn can_seek(&self) -> bool { true }
    #[zbus(property)]
    fn can_control(&self) -> bool { true }
}

/// A sun over water, in the song's colors.
fn draw_cover(path: &Path, [light, dark]: [[u8; 3]; 2]) -> bool {
    const N: usize = 320;
    let mut px = Vec::with_capacity(N * N * 4);
    for y in 0..N {
        for x in 0..N {
            let (a, b) = (x as f32 / N as f32 - 0.5, y as f32 / N as f32 - 0.42);
            let sun = (a * a + b * b).sqrt() < 0.24;
            let water = y > N * 6 / 10;
            let stripe = water && ((y as f32 * 0.16).sin() > 0.35) && a.abs() < 0.32 - b * 0.3;
            let t: f32 = if (sun && !water) || stripe { 1.0 } else if water { 0.08 } else { 0.12 + 0.35 * (b + 0.42) };
            for i in 0..3 {
                px.push((dark[i] as f32 + (light[i] as f32 - dark[i] as f32) * t) as u8);
            }
            px.push(255);
        }
    }
    write_cover(path, N as u32, &px)
}

fn play(ctx: &Ctx, songs: &[&'static Song], sound: bool, script: impl Fn(&Ctx, &dyn Fn(&dyn Fn(&mut State)))) -> Result<(), String> {
    let bus = |e: zbus::Error| format!("The player can't be made: {e}");
    let dir = ctx.own_folder()?;
    let songs = songs
        .iter()
        .map(|s| {
            // The bar keeps covers by where they are, so each song has its own place.
            let cover = dir.join(format!("{}.png", s.title.split(' ').next().unwrap_or("cover")));
            let there = !s.artist.is_empty() && draw_cover(&cover, s.cover);
            (*s, there.then_some(cover))
        })
        .collect();
    let state: Shared = Arc::new(Mutex::new(State {
        songs,
        at: 0,
        playing: true,
        position: (31_000_000, Instant::now()),
        volume: 1.0,
    }));
    let conn = Builder::session()
        .and_then(|b| b.serve_at(PATH, Root))
        .and_then(|b| b.serve_at(PATH, Player(state.clone())))
        .and_then(|b| b.name("org.mpris.MediaPlayer2.activity_lab"))
        .and_then(|b| b.build())
        .map_err(bus)?;
    let closing = conn.clone();
    ctx.at_end(move || {
        let _ = closing.close();
    });
    if sound {
        let state = state.clone();
        let title = state.lock().unwrap().songs[0].0.title;
        sound_of(ctx, "Activity Lab", title, move |t| {
            let s = state.lock().unwrap();
            if s.playing { beat(t) * s.volume as f32 } else { 0.0 }
        })?;
    }
    let player = conn.object_server().interface::<_, Player>(PATH).map_err(bus)?;
    let change = |f: &dyn Fn(&mut State)| {
        f(&mut state.lock().unwrap());
        zbus::block_on(async { player.get().tell(player.signal_emitter()).await });
    };
    script(ctx, &change);
    Ok(())
}

const RATE: f32 = 48_000.0;

/// A bass drum, a bass and a soft hiss, 112 beats a minute.
fn beat(t: f32) -> f32 {
    let beat = 60.0 / 112.0;
    let into = t % beat;
    let drum = (std::f32::consts::TAU * (48.0 * into + 6.0 * (1.0 - (-into * 30.0).exp()))).sin() * (-into * 9.0).exp();
    let bar = (t / (beat * 4.0)) as usize;
    let note = [55.0, 65.4, 49.0, 73.4][bar % 4];
    let half = t % (beat / 2.0);
    let bass = (std::f32::consts::TAU * note * 2.0 * t).sin() * (-half * 6.0).exp();
    let chord: f32 = [2.0f32, 3.0, 4.0]
        .iter()
        .map(|m| (std::f32::consts::TAU * note * 2.0 * m * t).sin())
        .sum::<f32>()
        / 3.0;
    let off = (t + beat / 2.0) % beat;
    0.5 * drum + 0.2 * bass + 0.1 * chord + 0.09 * noise(t) * (-off * 40.0).exp()
}

fn noise(t: f32) -> f32 {
    let n = (t * RATE) as u32;
    let n = n.wrapping_mul(1_664_525).rotate_left(13).wrapping_mul(1_013_904_223) ^ n;
    (n >> 8) as f32 / (1u32 << 23) as f32 - 1.0
}

/// Plays quietly what `wave` says, until the end of the test.
fn sound_of(ctx: &Ctx, app: &str, title: &str, wave: impl Fn(f32) -> f32 + Send + 'static) -> Result<(), String> {
    let props = serde_json::json!({"application.name": app, "media.name": title}).to_string();
    let mut c = command("pw-cat");
    c.args(["-p", "--raw", "--channels", "1", "--format", "s16", "--volume", "0.3", "-P", &props, "-"])
        .stdin(Stdio::piped());
    let mut child = spawn(&mut c)?;
    let mut to = child.stdin.take().ok_or("No way to the sound")?;
    ctx.at_end(move || end(&mut child, libc::SIGTERM));
    std::thread::spawn(move || {
        let begun = Instant::now();
        // The time starts over now and then, before it is too big to be exact.
        let mut n = 0u64;
        loop {
            let part: Vec<u8> = (0..2400u64)
                .flat_map(|i| {
                    let t = ((n + i) % (RATE as u64 * 60)) as f32 / RATE;
                    ((wave(t).clamp(-1.0, 1.0) * 30_000.0) as i16).to_le_bytes()
                })
                .collect();
            if to.write_all(&part).is_err() {
                return;
            }
            n += 2400;
            // Not far ahead, for a pause to be heard at once.
            let ahead = Duration::from_secs_f64(n as f64 / RATE as f64).saturating_sub(begun.elapsed());
            std::thread::sleep(ahead.saturating_sub(Duration::from_millis(150)));
        }
    });
    Ok(())
}

pub fn silent(ctx: &Ctx) -> Result<(), String> {
    play(ctx, &[&SONGS[0], &SONGS[1], &SONGS[2]], false, |ctx, _| {
        ctx.say("Plays without a sound");
        ctx.secs(45.0);
    })
}
pub fn with_sound(ctx: &Ctx) -> Result<(), String> {
    play(ctx, &[&SONGS[0]], true, |ctx, _| {
        ctx.say("Plays a quiet beat");
        ctx.secs(45.0);
    })
}
pub fn changes(ctx: &Ctx) -> Result<(), String> {
    play(ctx, &[&SONGS[0], &SONGS[1], &SONGS[2]], false, |ctx, change| {
        for s in &SONGS {
            ctx.say(s.title);
            if !ctx.secs(8.0) {
                return;
            }
            change(&|s| s.skip(1));
        }
        ctx.secs(8.0);
    })
}
pub fn paused(ctx: &Ctx) -> Result<(), String> {
    play(ctx, &[&SONGS[1]], false, |ctx, change| {
        for on in [true, false, true, false] {
            change(&|s| s.play(on));
            ctx.say(if on { "Plays" } else { "Paused" });
            if !ctx.secs(7.0) {
                return;
            }
        }
    })
}
pub fn no_artist(ctx: &Ctx) -> Result<(), String> {
    play(ctx, &[&UNNAMED], false, |ctx, _| {
        ctx.say("No artist, no cover");
        ctx.secs(25.0);
    })
}
pub fn long_names(ctx: &Ctx) -> Result<(), String> {
    play(ctx, &[&LONG, &JAPANESE], false, |ctx, change| {
        ctx.say("A very long name");
        if ctx.secs(12.0) {
            change(&|s| s.skip(1));
            ctx.say("A Japanese name");
            ctx.secs(12.0);
        }
    })
}
/// A sound from a browser beside the song, which gets a pill of its own.
pub fn two(ctx: &Ctx) -> Result<(), String> {
    play(ctx, &[&SONGS[2]], false, |ctx, _| {
        ctx.say("A song, and rain from a browser tab");
        let rain = |t: f32| 0.12 * noise(t) * (0.8 + 0.2 * (t * 0.7).sin());
        if let Err(e) = sound_of(ctx, "Firefox", "Rain on a tent for ten hours - YouTube", rain) {
            ctx.say(e);
        }
        ctx.secs(25.0);
    })
}

fn write_cover(path: &Path, n: u32, rgba: &[u8]) -> bool {
    write_png(path, n, n, rgba).is_ok()
}
