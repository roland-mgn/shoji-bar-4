//! Downloads: files written slowly and told to the bar as the browser bridge does, and a real one
//! that Zen gets from this computer.

use crate::bar;
use crate::clean;
use crate::engine::Ctx;
use serde_json::json;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(400);

/// A picture in the simplest format there is, which image viewers open: a sky over mountains.
struct Picture {
    width: u32,
    height: u32,
}

impl Picture {
    const HEAD: usize = 54;

    fn size(&self) -> usize {
        Self::HEAD + (self.width * self.height * 3) as usize
    }

    fn head(&self) -> Vec<u8> {
        let mut h = b"BM".to_vec();
        for n in [self.size() as u32, 0, Self::HEAD as u32, 40, self.width, self.height] {
            h.extend(n.to_le_bytes());
        }
        h.extend(1u16.to_le_bytes());
        h.extend(24u16.to_le_bytes());
        h.extend([0u8; 24]);
        h
    }

    /// Rows go from the bottom to the top.
    fn row(&self, y: u32) -> Vec<u8> {
        let up = y as f32 / self.height as f32;
        (0..self.width)
            .flat_map(|x| {
                let a = x as f32 / self.width as f32;
                let ridge = |base: f32, size: f32, f: f32| {
                    base + size * ((a * f).sin() + 0.5 * (a * f * 2.7 + 1.0).sin())
                };
                let c: [f32; 3] = if up < ridge(0.22, 0.05, 9.0) {
                    [46.0, 58.0, 38.0]
                } else if up < ridge(0.42, 0.08, 6.0) {
                    [112.0, 88.0, 74.0]
                } else {
                    [220.0 - 60.0 * up, 190.0 - 70.0 * up, 255.0 - 170.0 * up]
                };
                c.map(|v| v as u8)
            })
            .collect()
    }
}

struct Download {
    id: i64,
    path: PathBuf,
    /// What the bar is told of the size.
    total: Option<u64>,
}

impl Download {
    fn new(ctx: &Ctx, name: &str, total: Option<u64>) -> Result<Self, String> {
        let id = clean::next_download();
        let path = ctx.own_folder()?.join(name);
        ctx.at_end(move || clean::forget_download(id));
        Ok(Self { id, path, total })
    }

    fn tell(&self, event: &str, state: &str, done: u64, more: serde_json::Value) -> Result<(), String> {
        let mut dl = json!({
            "id": self.id,
            "state": state,
            "filename": self.path,
            "url": "http://127.0.0.1/activity-lab",
            "bytesReceived": done,
            "totalBytes": self.total.map_or(-1, |t| t as i64),
            "paused": false,
            "canResume": false,
        });
        for (k, v) in more.as_object().into_iter().flatten() {
            dl[k] = v.clone();
        }
        bar::send_json("browser-download", &json!({"event": event, "download": dl})).map(drop)
    }
}

/// What happens to one on its way.
#[derive(Clone, Copy, PartialEq)]
enum Fate {
    Arrives,
    Pauses,
    Fails,
}

/// Writes the picture in about `secs`, not always as fast.
fn slowly(ctx: &Ctx, name: &str, secs: f32, known: bool, fate: Fate) -> Result<(), String> {
    let p = Picture { width: 3840, height: 2160 };
    let size = p.size() as u64;
    let d = Download::new(ctx, name, known.then_some(size))?;
    let io = |e: std::io::Error| format!("Can't write the file: {e}");
    let mut f = File::create(&d.path).map_err(io)?;
    f.write_all(&p.head()).map_err(io)?;
    d.tell("created", "in_progress", 0, json!({}))?;
    let ticks = (secs / TICK.as_secs_f32()).max(1.0);
    let (mut row, mut wait) = (0u32, 0.0f32);
    let mut paused = false;
    while row < p.height {
        if !ctx.sleep(TICK) {
            return Ok(());
        }
        wait += 1.0;
        let speed = 1.0 + 0.55 * (wait * 0.45).sin() + 0.25 * (wait * 1.7).sin();
        let rows = (p.height as f32 / ticks * speed).max(1.0) as u32;
        for y in row..(row + rows).min(p.height) {
            f.write_all(&p.row(y)).map_err(io)?;
        }
        row = (row + rows).min(p.height);
        let done = size * row as u64 / p.height as u64;
        ctx.say(format!("{}% has come", 100 * row / p.height));
        d.tell("changed", "in_progress", done, json!({}))?;
        let half = row > p.height * 45 / 100;
        if half && fate == Fate::Fails {
            ctx.say("The connection broke");
            d.tell("changed", "interrupted", done, json!({"error": "NETWORK_FAILED"}))?;
            ctx.secs(22.0);
            return Ok(());
        }
        if half && fate == Fate::Pauses && !paused {
            paused = true;
            ctx.say("Paused");
            d.tell("changed", "in_progress", done, json!({"paused": true, "canResume": true}))?;
            if !ctx.secs(8.0) {
                return Ok(());
            }
        }
    }
    drop(f);
    ctx.say("Arrived");
    d.tell("changed", "complete", size, json!({"totalBytes": size}))
}

pub fn normal(ctx: &Ctx) -> Result<(), String> {
    slowly(ctx, "mountains.bmp", 16.0, true, Fate::Arrives)
}
pub fn second(ctx: &Ctx) -> Result<(), String> {
    slowly(ctx, "A very long file name that no pill has room for (final version 3).bmp", 22.0, true, Fate::Arrives)
}
pub fn third(ctx: &Ctx) -> Result<(), String> {
    slowly(ctx, "山の写真.bmp", 10.0, true, Fate::Arrives)
}
pub fn unknown(ctx: &Ctx) -> Result<(), String> {
    slowly(ctx, "mountains.bmp", 14.0, false, Fate::Arrives)
}
pub fn paused(ctx: &Ctx) -> Result<(), String> {
    slowly(ctx, "mountains.bmp", 14.0, true, Fate::Pauses)
}
pub fn failed(ctx: &Ctx) -> Result<(), String> {
    slowly(ctx, "mountains.bmp", 14.0, true, Fate::Fails)
}

/// There at once, which still has to show.
pub fn quick(ctx: &Ctx) -> Result<(), String> {
    let p = Picture { width: 320, height: 180 };
    let d = Download::new(ctx, "stamp.bmp", Some(p.size() as u64))?;
    let mut raw = p.head();
    (0..p.height).for_each(|y| raw.extend(p.row(y)));
    std::fs::write(&d.path, raw).map_err(|e| e.to_string())?;
    d.tell("created", "complete", p.size() as u64, json!({}))
}

/// A program, for which the island has Run instead of Open.
pub fn program(ctx: &Ctx) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let script = "#!/bin/sh\necho 'Hello from Activity Lab. This program does nothing else.'\nsleep 6\n";
    let d = Download::new(ctx, "hello.sh", Some(script.len() as u64))?;
    std::fs::write(&d.path, script).map_err(|e| e.to_string())?;
    let _ = std::fs::set_permissions(&d.path, std::fs::Permissions::from_mode(0o700));
    d.tell("created", "complete", script.len() as u64, json!({}))
}

// ---------------------------------------------------------------------------
// A real one in Zen
// ---------------------------------------------------------------------------

const REAL_SIZE: u64 = 24 * 1024 * 1024;
const REAL_SPEED: u64 = 1536 * 1024;

pub fn in_zen(ctx: &Ctx) -> Result<(), String> {
    let folder = clean::downloads_folder().ok_or("There is no Downloads folder")?;
    let mut random = [0u8; 8];
    File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut random))
        .map_err(|e| e.to_string())?;
    let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let name = format!("activity-lab-{token}.bin");
    clean::note_zen_file(&name)?;
    let gone = name.clone();
    ctx.at_end(move || clean::remove_zen_file(&gone));

    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let mut zen = Command::new("zen-browser");
    // Not one of the lab's programs: if Zen starts with this it stays open.
    zen.arg(format!("http://127.0.0.1:{port}/{token}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let mut zen = zen.spawn().map_err(|_| "Zen doesn't start".to_owned())?;
    std::thread::spawn(move || zen.wait());
    ctx.say("Click Download in Zen");

    let sent = Arc::new(AtomicU64::new(0));
    let open = Arc::new(());
    let begun = Instant::now();
    let file = folder.join(&name);
    loop {
        if let Ok((stream, _)) = listener.accept() {
            let (token, name, sent) = (token.clone(), name.clone(), sent.clone());
            let open = Arc::downgrade(&open);
            std::thread::spawn(move || {
                let _ = answer(stream, &token, &name, &sent, || open.strong_count() > 0);
            });
        }
        if !ctx.sleep(Duration::from_millis(100)) {
            return Ok(());
        }
        let n = sent.load(Ordering::Relaxed);
        if n > 0 {
            ctx.say(format!("{}% has come", (100 * n / REAL_SIZE).min(100)));
        }
        if std::fs::metadata(&file).is_ok_and(|m| m.len() == REAL_SIZE) {
            ctx.say("Arrived");
            return Ok(());
        }
        if begun.elapsed() > Duration::from_secs(180) {
            return Err("Nothing was downloaded in three minutes".into());
        }
    }
}

/// One request: the page, or the file from where the browser wants it.
fn answer(
    mut s: TcpStream,
    token: &str,
    name: &str,
    sent: &AtomicU64,
    go_on: impl Fn() -> bool,
) -> std::io::Result<()> {
    s.set_nonblocking(false)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.set_write_timeout(Some(Duration::from_secs(60)))?;
    let mut lines = BufReader::new(s.try_clone()?).take(16 * 1024).lines();
    let first = lines.next().transpose()?.unwrap_or_default();
    let mut from = 0u64;
    for l in lines {
        let l = l?.to_ascii_lowercase();
        if l.is_empty() {
            break;
        }
        if let Some(r) = l.strip_prefix("range: bytes=") {
            from = r.split('-').next().and_then(|n| n.parse().ok()).unwrap_or(0);
        }
    }
    let path = first.split(' ').nth(1).unwrap_or("");
    if path == format!("/{token}") {
        let page = PAGE.replace("FILE", &format!("/{token}/{name}"));
        return write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
    }
    if path != format!("/{token}/{name}") {
        return write!(s, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    let from = from.min(REAL_SIZE);
    let (code, range) = if from > 0 {
        ("206 Partial Content", format!("Content-Range: bytes {from}-{}/{REAL_SIZE}\r\n", REAL_SIZE - 1))
    } else {
        ("200 OK", String::new())
    };
    write!(
        s,
        "HTTP/1.1 {code}\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nETag: \"{token}\"\r\nCache-Control: no-store\r\n{range}Connection: close\r\n\r\n",
        REAL_SIZE - from
    )?;
    if first.starts_with("HEAD") {
        return Ok(());
    }
    let part = vec![0u8; (REAL_SPEED / 10) as usize];
    let mut at = from;
    while at < REAL_SIZE && go_on() {
        let n = part.len().min((REAL_SIZE - at) as usize);
        s.write_all(&part[..n])?;
        at += n as u64;
        sent.store(at, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

const PAGE: &str = r#"<!doctype html><html lang="en"><meta charset="utf-8"><title>Activity Lab download</title>
<style>:root{color-scheme:dark}body{font:17px/1.6 "Roboto Flex",system-ui,sans-serif;background:#0d1017;color:#fff;display:grid;place-content:center;min-height:100vh;margin:0;padding:24px;box-sizing:border-box}
main{max-width:30rem}h1{font-size:28px;font-weight:500;margin:0 0 8px}p{margin:0 0 28px;color:#ffffffb0}
a{display:inline-block;padding:12px 26px;border-radius:99px;background:#8ecbff;color:#06243a;font-weight:600;text-decoration:none}a:focus-visible{outline:3px solid #fff;outline-offset:3px}</style>
<main><h1>A download from this computer</h1><p>24 MB of nothing, sent slowly for about 16 seconds. Activity Lab deletes it from your Downloads folder two minutes later.</p><a href="FILE">Download</a></main></html>"#;

/// For the copies, which need something to copy.
pub fn write_picture(path: &Path) -> std::io::Result<u64> {
    let p = Picture { width: 3840, height: 2160 };
    let mut f = std::io::BufWriter::new(File::create(path)?);
    f.write_all(&p.head())?;
    for y in 0..p.height {
        f.write_all(&p.row(y))?;
    }
    f.flush()?;
    Ok(p.size() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_as_big_as_it_says() {
        let p = Picture { width: 320, height: 180 };
        assert_eq!(p.head().len(), Picture::HEAD);
        assert_eq!(p.row(3).len(), 320 * 3);
        // Rows have to be a multiple of four bytes.
        assert_eq!(p.row(0).len() % 4, 0);
        assert_eq!(p.size(), 54 + 320 * 180 * 3);
    }
}
