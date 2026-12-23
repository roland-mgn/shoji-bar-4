//! Follows the browser through a list of songs and keeps four numbers for every 1/60 s of each, at
//! the place in the song where they were heard. Any other song is ignored, and no sound is saved.

use crate::listen::{base64, spectrum::Ear};
use std::{collections::HashMap, fs, io::Read, process::{Command, Stdio}, sync::mpsc, thread, time::{Duration, Instant}};

struct Now { id: String, at: f64, long: f64, seen: Instant }
#[derive(Clone)]
struct Song { name: String, long: f64, got: Vec<Option<[f32; 4]>>, said: usize }

/// What was heard without a break. Browsers tell the place in the song in whole seconds, always a
/// little behind, so the furthest they told is the right one, and only then the stretch is put there.
struct Stretch { id: String, long: f64, begun: Instant, four: Vec<[f32; 4]>, offset: f64, good: Instant }

impl Stretch {
    /// Where in the song it began.
    fn from(&self) -> i64 { (self.offset * 60.0).round() as i64 }
}

impl Song {
    fn put(&mut self, s: &Stretch) {
        // Not what came after the last time it was known to play.
        let till = (s.good.duration_since(s.begun).as_secs_f64() * 60.0) as usize;
        for (i, four) in s.four.iter().take(till).enumerate() {
            if let Some(g) = usize::try_from(s.from() + i as i64).ok().and_then(|i| self.got.get_mut(i)) && four.iter().any(|v| *v > 0.0) { *g = Some(*four); }
        }
    }
    fn part(&self) -> f64 { self.got.iter().flatten().count() as f64 / self.got.len().max(1) as f64 }
    fn save(&self, path: &str) {
        let bytes: Vec<u8> = self.got.iter().flat_map(|g| g.unwrap_or([0.0; 4])).flat_map(|v| (((v.max(1e-9).log2() + 20.0) / 20.0 * 65535.0).round().clamp(0.0, 65535.0) as u16).to_le_bytes()).collect();
        let text = serde_json::json!({ "name": self.name, "seconds": self.long, "part": self.part(), "raw": base64(&bytes) }).to_string();
        fs::write(format!("{path}.new"), text).unwrap();
        fs::rename(format!("{path}.new"), path).unwrap();
    }
}

/// What plays, if it plays.
fn ask() -> Option<Now> {
    let o = Command::new("playerctl").args(["-p", &std::env::var("PLAYER").unwrap_or("firefox".into()), "metadata", "--format", "{{status}}\t{{position}}\t{{mpris:length}}\t{{xesam:url}}"]).stderr(Stdio::null()).output().ok()?;
    let seen = Instant::now();
    let s = String::from_utf8_lossy(&o.stdout);
    let f: Vec<&str> = s.trim().split('\t').collect();
    if f.len() < 4 || f[0] != "Playing" { return None; }
    let id = f[3].split("v=").nth(1)?.split('&').next()?.to_owned();
    Some(Now { id, at: f[1].parse::<f64>().ok()? / 1e6, long: f[2].parse::<f64>().ok()? / 1e6, seen })
}

/// Puts a stretch into its song. An advertisement has another length than the song: the longest is the song.
fn keep(songs: &mut HashMap<String, Song>, names: &HashMap<String, String>, s: &Stretch) {
    let song = songs.entry(s.id.clone()).or_insert_with(|| Song { name: names[&s.id].clone(), long: 0.0, got: Vec::new(), said: 0 });
    if s.long > song.long + 2.0 { song.long = s.long; song.got = vec![None; (s.long * 60.0) as usize]; }
    if s.long > song.long - 2.0 { song.put(s); }
}

pub fn follow(list: &str, dir: &str, hours: f64) {
    let names: HashMap<String, String> = fs::read_to_string(list).unwrap().lines().filter_map(|l| l.split_once('\t')).map(|(a, b)| (a.into(), b.into())).collect();
    let (send, get) = mpsc::sync_channel::<Vec<u8>>(1024);
    thread::spawn(move || loop {
        let target: Vec<String> = std::env::var("LISTEN_TO").map(|t| vec!["--target".into(), t]).unwrap_or_default();
        let mut c = Command::new("pw-record").args(target).args(["--raw", "--format", "f32", "--rate", "24000", "--channels", "1", "--latency", "20ms", "-P",
            r#"{ stream.capture.sink=true node.passive=true application.name="player-lab" media.name="shoji-spectrum" }"#, "-"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("pw-record did not start");
        let (mut o, mut buf) = (c.stdout.take().unwrap(), [0u8; 1600]);
        while let Ok(n @ 1..) = o.read(&mut buf) { if send.send(buf[..n].to_vec()).is_err() { let _ = c.kill(); return; } }
        let _ = c.wait();
        thread::sleep(Duration::from_secs(1));
    });
    let (tell, told) = mpsc::channel();
    thread::spawn(move || loop { if tell.send(ask()).is_err() { return; } thread::sleep(Duration::from_millis(250)); });

    let (mut songs, mut ear, mut left) = (HashMap::<String, Song>::new(), Ear::new(), Vec::new());
    // From an earlier run.
    for (id, name) in &names {
        let Some(v) = fs::read_to_string(format!("{dir}/{id}.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else { continue };
        let raw = unbase64(v["raw"].as_str().unwrap_or(""));
        let got = raw.chunks_exact(8).map(|c| {
            let u: [u16; 4] = std::array::from_fn(|i| u16::from_le_bytes([c[2 * i], c[2 * i + 1]]));
            u.iter().any(|u| *u > 0).then(|| u.map(|u| if u > 0 { 2f32.powf(u as f32 / 65535.0 * 20.0 - 20.0) } else { 0.0 }))
        }).collect();
        songs.insert(id.clone(), Song { name: name.clone(), long: v["seconds"].as_f64().unwrap_or(0.0), got, said: 0 });
    }
    let (mut now, mut heard, mut saved): (Option<Stretch>, Instant, Instant) = (None, Instant::now(), Instant::now());
    let begun = Instant::now();
    println!("Following. {} songs on the list, {} begun before.", names.len(), songs.len());
    while begun.elapsed().as_secs_f64() < hours * 3600.0 {
        while let Ok(n) = told.try_recv() {
            let n = n.filter(|n| names.contains_key(&n.id) && n.long > 20.0);
            if let (Some(s), Some(n)) = (&mut now, &n) && s.id == n.id && (s.long - n.long).abs() < 2.0 {
                let offset = n.at - n.seen.duration_since(s.begun).as_secs_f64();
                // Further off than whole seconds explain: someone moved in the song.
                if offset - s.offset < 1.5 && s.offset - offset < 2.5 {
                    s.offset = s.offset.max(offset);
                    s.good = n.seen;
                    continue;
                }
            }
            if let Some(s) = now.take() { keep(&mut songs, &names, &s); }
            now = n.map(|n| Stretch { id: n.id, long: n.long, begun: Instant::now(), four: Vec::new(), offset: n.at + n.seen.elapsed().as_secs_f64(), good: n.seen.max(Instant::now()) });
        }
        if let Ok(d) = get.recv_timeout(Duration::from_millis(100)) {
            // The sound output slept: what comes now does not follow what came before.
            if heard.elapsed().as_millis() > 400 && let Some(s) = now.take() { keep(&mut songs, &names, &s); }
            heard = Instant::now();
            left.extend_from_slice(&d);
        }
        let whole = left.len() / 4 * 4;
        for c in left[..whole].chunks_exact(4) {
            if let Some(four) = ear.hear(f32::from_ne_bytes(c.try_into().unwrap())) && let Some(s) = &mut now { s.four.push(four); }
        }
        left.drain(..whole);
        if saved.elapsed().as_secs() >= 5 {
            saved = Instant::now();
            // As if the stretch ended here, for it can still move a little.
            let mut all = songs.clone();
            if let Some(s) = &now { keep(&mut all, &names, s); }
            for (id, s) in &all {
                let p = (s.part() * 100.0) as usize;
                if p == s.said { continue; }
                s.save(&format!("{dir}/{id}.json"));
                if p / 25 > s.said / 25 || (p >= 97 && s.said < 97) { println!("{p}% of {}", s.name); }
                if let Some(s) = songs.get_mut(id) { s.said = p; } else { songs.insert(id.clone(), Song { got: vec![None; s.got.len()], said: p, ..s.clone() }); }
            }
            if all.len() == names.len() && all.values().all(|s| s.part() >= 0.97) { println!("All songs are complete."); return; }
        }
    }
    println!("Time is up.");
}

fn unbase64(s: &str) -> Vec<u8> {
    let v = |c: u8| match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' => 62, _ => 63 } as u32;
    s.as_bytes().chunks_exact(4).flat_map(|c| {
        let n = c.iter().fold(0, |n, c| n << 6 | if *c == b'=' { 0 } else { v(*c) });
        n.to_be_bytes()[1..4 - c.iter().filter(|c| **c == b'=').count()].to_vec()
    }).collect()
}
