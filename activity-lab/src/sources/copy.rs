//! A slow copy that tells of itself over D-Bus as Dolphin's do, and does what the island asks.

use crate::engine::Ctx;
use crate::sources::download::write_picture;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedObjectPath, Value};

const SERVICE: &str = "org.kde.JobViewServer";
const VIEW: &str = "org.kde.JobViewV3";
/// It can be cancelled and paused.
const CAN: i32 = 1 | 2;
/// What KDE's jobs end with when someone cancelled them.
const CANCELLED: u32 = 1;

type Props<'a> = HashMap<&'a str, Value<'a>>;

pub fn works(ctx: &Ctx) -> Result<(), String> {
    copy(ctx, false)
}

pub fn fails(ctx: &Ctx) -> Result<(), String> {
    copy(ctx, true)
}

fn copy(ctx: &Ctx, fails: bool) -> Result<(), String> {
    let bus = |e: zbus::Error| format!("The bar doesn't take jobs: {e}");
    let io = |e: std::io::Error| format!("Can't copy: {e}");
    let dir = ctx.own_folder()?;
    let (from, to) = (dir.join("mountains.bmp"), dir.join("copy of mountains.bmp"));
    let size = write_picture(&from).map_err(io)?;

    let conn = Connection::session().map_err(bus)?;
    let closing = conn.clone();
    ctx.at_end(move || {
        let _ = closing.close();
    });
    let hints = Props::from([
        ("appName", Value::from("Activity Lab")),
        ("title", Value::from("Copying")),
        ("destUrl", Value::from(format!("file://{}", to.display()).replace(' ', "%20"))),
        ("descriptionLabel1", Value::from("Source")),
        ("descriptionValue1", Value::from(from.display().to_string())),
        ("descriptionLabel2", Value::from("Destination")),
        ("descriptionValue2", Value::from(to.display().to_string())),
        ("totalBytes", Value::from(size)),
        ("totalFiles", Value::from(1u64)),
    ]);
    let path: OwnedObjectPath = conn
        .call_method(
            Some(SERVICE),
            "/JobViewServer",
            Some("org.kde.JobViewServerV2"),
            "requestView",
            &("org.kde.dolphin", CAN, hints),
        )
        .and_then(|m| m.body().deserialize())
        .map_err(bus)?;

    let paused = Arc::new(AtomicBool::new(false));
    let cancelled = Arc::new(AtomicBool::new(false));
    listen(&conn, &path, paused.clone(), cancelled.clone()).map_err(bus)?;
    let tell = |p: Props| {
        conn.call_method(Some(SERVICE), &path, Some(VIEW), "update", &(p,))
            .map(drop)
            .map_err(bus)
    };
    let finish = |code: u32, message: &str| {
        conn.call_method(Some(SERVICE), &path, Some(VIEW), "terminate", &(code, message, Props::new()))
            .map(drop)
            .map_err(bus)
    };

    let mut source = File::open(&from).map_err(io)?;
    let mut target = File::create(&to).map_err(io)?;
    let mut part = vec![0u8; size as usize / 70];
    let (mut done, mut was_paused, mut last) = (0u64, false, Instant::now());
    while done < size {
        if !ctx.sleep(Duration::from_millis(250)) || cancelled.load(Ordering::Relaxed) {
            let _ = finish(CANCELLED, "");
            // Nothing worth keeping.
            ctx.quit();
            return Ok(());
        }
        let now_paused = paused.load(Ordering::Relaxed);
        if now_paused != was_paused {
            was_paused = now_paused;
            tell(Props::from([("suspended", Value::from(now_paused))]))?;
        }
        if now_paused {
            ctx.say("Paused from the island");
            last = Instant::now();
            continue;
        }
        let n = source.read(&mut part).map_err(io)?;
        target.write_all(&part[..n]).map_err(io)?;
        done += n as u64;
        let speed = n as f64 / last.elapsed().as_secs_f64().max(0.05);
        last = Instant::now();
        ctx.say(format!("{}% copied", 100 * done / size));
        tell(Props::from([
            ("processedBytes", Value::from(done)),
            ("percent", Value::from((100 * done / size) as u32)),
            ("speed", Value::from(speed as u64)),
        ]))?;
        if fails && done > size / 2 {
            ctx.say("No room left, it says");
            finish(111, "There is not enough space on the disk")?;
            ctx.secs(22.0);
            return Ok(());
        }
    }
    drop(target);
    ctx.say("Copied");
    finish(0, "")
}

/// Hears the island's buttons until the connection is closed.
fn listen(
    conn: &Connection,
    path: &OwnedObjectPath,
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
) -> zbus::Result<()> {
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(VIEW)?
        .path(path.as_str())?
        .build();
    let signals = MessageIterator::for_match_rule(rule, conn, None)?;
    std::thread::spawn(move || {
        for m in signals.flatten() {
            match m.header().member().map(|n| n.as_str()) {
                Some("suspendRequested") => paused.store(true, Ordering::Relaxed),
                Some("resumeRequested") => paused.store(false, Ordering::Relaxed),
                Some("cancelRequested") => cancelled.store(true, Ordering::Relaxed),
                _ => {}
            }
        }
    });
    Ok(())
}
