//! Microphone, camera and screen in use, without anything being recorded.

use crate::clean::{self, MICROPHONE, command, end};
use crate::engine::Ctx;
use crate::sources::spawn;
use std::fs::{File, OpenOptions};
use std::process::Child;
use std::time::{Duration, Instant};

const SCREEN: &str = "activity-lab-screen";
const VIEWER: &str = "activity-lab-viewer";

fn ends_with(ctx: &Ctx, mut child: Child) {
    ctx.at_end(move || end(&mut child, libc::SIGTERM));
}

/// Listens to a silent microphone made for it. The real one would switch Bluetooth headphones to
/// their mode for calls.
fn listen(ctx: &Ctx, muted: bool) -> Result<(), String> {
    clean::unload_microphone();
    ctx.at_end(clean::unload_microphone);
    let made = command("pactl")
        .args(["load-module", "module-null-sink", "media.class=Audio/Source/Virtual"])
        .arg(format!("sink_name={MICROPHONE}"))
        .args([
            "channel_map=mono",
            // Last in line to be the microphone programs get if they don't ask for one.
            "sink_properties=node.description=\"Activity-Lab-(silent)\" priority.session=1 priority.driver=1",
        ])
        .status();
    if !made.is_ok_and(|s| s.success()) {
        return Err("The silent microphone can't be made".into());
    }
    // The sound system remembers this by name, so it is said each time.
    let mute = if muted { "1" } else { "0" };
    let _ = command("pactl")
        .args(["set-source-mute", MICROPHONE, mute])
        .status();
    let child = spawn(command("pw-cat").args(["-r", "--raw", "--channels", "1", "--target", MICROPHONE]).args([
        "-P",
        r#"{ application.name="Activity Lab" media.name="Voice test" node.dont-fallback=true }"#,
        "-",
    ]))?;
    ends_with(ctx, child);
    Ok(())
}

/// Has the camera's device open, as the bar looks for, but never asks it for a picture.
fn look(ctx: &Ctx) -> Result<(), String> {
    let device: File = (0..10)
        .find_map(|i| {
            OpenOptions::new()
                .read(true)
                .open(format!("/dev/video{i}"))
                .ok()
        })
        .ok_or("There is no camera that can be opened")?;
    ctx.at_end(move || drop(device));
    Ok(())
}

/// Shares a test picture that nobody sees, never the real screen.
fn share(ctx: &Ctx) -> Result<(), String> {
    let source = spawn(command("gst-launch-1.0").args(["-q", "videotestsrc", "is-live=true", "pattern=ball", "!"]).args([
        "video/x-raw,format=BGRx,width=320,height=180,framerate=5/1",
        "!",
        "pipewiresink",
        "mode=provide",
        &format!("stream-properties=props,media.class=Video/Source,node.name={SCREEN},node.description=Test-picture,media.name=screen"),
    ]))?;
    ends_with(ctx, source);
    // Not connected by itself, as that could take the webcam.
    let viewer = spawn(command("gst-launch-1.0").args([
        "-q",
        "pipewiresrc",
        "autoconnect=false",
        &format!("stream-properties=props,node.name={VIEWER},media.name=viewer"),
        "!",
        "fakesink",
        "sync=false",
    ]))?;
    ends_with(ctx, viewer);
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(5) {
        if command("pw-link").args([SCREEN, VIEWER]).status().is_ok_and(|s| s.success()) {
            return Ok(());
        }
        if !ctx.secs(0.3) {
            return Ok(());
        }
    }
    Err("The test picture can't be shared".into())
}

fn hold(ctx: &Ctx, says: &str) {
    ctx.say(says);
    ctx.secs(20.0);
}

pub fn microphone(ctx: &Ctx) -> Result<(), String> {
    listen(ctx, false)?;
    hold(ctx, "Listens to silence");
    Ok(())
}
pub fn muted(ctx: &Ctx) -> Result<(), String> {
    listen(ctx, true)?;
    hold(ctx, "Listens to a muted microphone");
    Ok(())
}
pub fn camera(ctx: &Ctx) -> Result<(), String> {
    look(ctx)?;
    hold(ctx, "Has the camera open");
    Ok(())
}
pub fn screen(ctx: &Ctx) -> Result<(), String> {
    share(ctx)?;
    hold(ctx, "Shares a test picture");
    Ok(())
}
/// One after the other, for the pill to grow with each.
pub fn all(ctx: &Ctx) -> Result<(), String> {
    ctx.say("Microphone");
    listen(ctx, false)?;
    if !ctx.secs(5.0) {
        return Ok(());
    }
    ctx.say("Microphone and camera");
    look(ctx)?;
    if !ctx.secs(6.0) {
        return Ok(());
    }
    share(ctx)?;
    hold(ctx, "All three");
    Ok(())
}
