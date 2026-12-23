//! Listens to what the computer plays, as the bar does, and keeps four numbers for every 1/60 s.
//! The sound itself is never written anywhere.

use std::{fs, io::{Read, Write}, path::Path, process::{Command, Stdio}, time::Duration};

pub mod spectrum {
    include!(concat!(env!("OUT_DIR"), "/spectrum.rs"));
    /// The samples of the last moment to the four strengths, before the bar evens them out.
    pub struct Ear { window: [f32; FFT_SIZE], ring: [f32; FFT_SIZE], pos: usize, fill: usize }
    impl Ear {
        pub fn new() -> Self {
            Self { window: hann_window(FFT_SIZE), ring: [0.0; FFT_SIZE], pos: 0, fill: 0 }
        }
        pub fn hear(&mut self, sample: f32) -> Option<[f32; 4]> {
            self.ring[self.pos] = if sample.is_finite() { sample } else { 0.0 };
            self.pos = (self.pos + 1) % FFT_SIZE;
            self.fill += 1;
            if self.fill < HOP_SAMPLES {
                return None;
            }
            self.fill = 0;
            let mut re: [f32; FFT_SIZE] = std::array::from_fn(|i| self.ring[(self.pos + i) % FFT_SIZE] * self.window[i]);
            let mut im = [0.0; FFT_SIZE];
            fft_radix2(&mut re, &mut im);
            Some(extract_4_bands(&re, &im, SAMPLE_RATE))
        }
    }
}

const SILENT: f32 = 0.0004;
/// So long without a sound is the end of the song.
const END: usize = 60 * 5;
const LONGEST: usize = 60 * 60 * 15;

pub fn base64(d: &[u8]) -> String {
    const C: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    d.chunks(3).flat_map(|c| {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        (0..4).map(move |i| if i <= c.len() { C[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' })
    }).collect()
}

/// `raw` is where samples come from instead of the computer's sound, for tests.
pub fn listen(name: &str, out: &str, raw: Option<&str>) {
    let mut child = None;
    let mut from: Box<dyn Read + Send> = if let Some(f) = raw {
        Box::new(fs::File::open(f).unwrap())
    } else {
        // Another sound output than the usual one, for tests.
        let target: Vec<String> = std::env::var("LISTEN_TO").map(|t| vec!["--target".into(), t]).unwrap_or_default();
        let mut c = Command::new("pw-record").args(target).args(["--raw", "--format", "f32", "--rate", "24000", "--channels", "1", "--latency", "20ms", "-P",
            r#"{ stream.capture.sink=true node.passive=true application.name="player-lab" media.name="shoji-spectrum" }"#, "-"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("pw-record did not start");
        let o = c.stdout.take().unwrap();
        child = Some(c);
        println!("Listening. Start the song now. I stop by myself 5 seconds after it ends, or press Enter.");
        Box::new(o)
    };
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    if raw.is_none() {
        let s = stop.clone();
        // Without a terminal there is no Enter, and the end of the input is not one.
        std::thread::spawn(move || if matches!(std::io::stdin().read_line(&mut String::new()), Ok(n) if n > 0) { s.store(true, std::sync::atomic::Ordering::Relaxed) });
    }
    // Read apart from the rest: once nothing plays, the sound output sleeps and sends nothing at all.
    let (send, get) = std::sync::mpsc::sync_channel::<Vec<u8>>(1024);
    std::thread::spawn(move || {
        let mut buf = [0u8; 1600];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            if send.send(buf[..n].to_vec()).is_err() { break; }
        }
    });
    let (mut ear, mut all, mut silent, mut left) = (spectrum::Ear::new(), Vec::<[f32; 4]>::new(), 0, Vec::new());
    let mut last = std::time::Instant::now();
    'song: loop {
        if stop.load(std::sync::atomic::Ordering::Relaxed) { break; }
        match get.recv_timeout(Duration::from_millis(200)) {
            Ok(d) => { left.extend_from_slice(&d); last = std::time::Instant::now(); }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(_) if !all.is_empty() && last.elapsed().as_secs() >= 5 => break,
            Err(_) => continue,
        }
        let whole = left.len() / 4 * 4;
        for c in left[..whole].chunks_exact(4) {
            let Some(four) = ear.hear(f32::from_ne_bytes(c.try_into().unwrap())) else { continue };
            let quiet = four.iter().all(|v| *v < SILENT);
            // It begins with the first sound.
            if all.is_empty() && quiet { continue; }
            all.push(four);
            silent = if quiet { silent + 1 } else { 0 };
            if all.len() % 600 == 0 && raw.is_none() { print!("\r{} s ", all.len() / 60); let _ = std::io::stdout().flush(); }
            if silent >= END || all.len() >= LONGEST { break 'song; }
        }
        left.drain(..whole);
    }
    if let Some(mut c) = child { let _ = c.kill(); let _ = c.wait(); std::thread::sleep(Duration::from_millis(20)); }
    all.truncate(all.len() - silent);
    if all.is_empty() { println!("I heard nothing. Is the song playing on this computer?"); std::process::exit(1); }
    // 16 bits on a scale of loudness, from 2^-20 to 1.
    let bytes: Vec<u8> = all.iter().flatten().flat_map(|v| (((v.max(1e-9).log2() + 20.0) / 20.0 * 65535.0).round().clamp(0.0, 65535.0) as u16).to_le_bytes()).collect();
    if let Some(d) = Path::new(out).parent() { let _ = fs::create_dir_all(d); }
    fs::write(out, serde_json::json!({ "name": name, "seconds": all.len() as f32 / 60.0, "raw": base64(&bytes) }).to_string()).unwrap();
    println!("\nKept {} s of {name}: {} moments of 4 numbers, {} KB. No sound was saved.", all.len() / 60, all.len(), bytes.len() * 4 / 3 / 1024);
}
