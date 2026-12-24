//! Work for the NVIDIA card.

use crate::clean::{command, end};
use crate::engine::Ctx;
use crate::sources::spawn;
use std::process::Child;
use std::time::{Duration, Instant};

pub fn awake(ctx: &Ctx) -> Result<(), String> {
    let c = spawn(command("nvidia-smi").args(["--query-gpu=power.draw", "--format=csv", "-lms", "1000"]))?;
    ctx.say("Asked how it is once a second");
    hold(ctx, vec![c], 20)
}

/// Scales made-up pictures on the card. `rate` is how many a second, or as many as go.
fn scale(rate: Option<u32>) -> Result<Child, String> {
    let mut c = command("ffmpeg");
    c.args(["-v", "error", "-nostdin", "-init_hw_device", "cuda=c", "-filter_hw_device", "c"]);
    if rate.is_some() {
        c.arg("-re");
    }
    let fps = rate.unwrap_or(60);
    let steps = if rate.is_some() { 2 } else { 12 };
    // One picture, sent to the card once and then used over and over: the work is all the card's.
    let mut filter = format!("color=c=teal:s=1280x720:r={fps},format=nv12,hwupload_cuda");
    for _ in 0..steps {
        filter.push_str(",scale_cuda=7680:4320:interp_algo=lanczos,scale_cuda=1280:720:interp_algo=lanczos");
    }
    c.args(["-f", "lavfi", "-i", &filter, "-f", "null", "-"]);
    spawn(&mut c)
}

/// Lets them work, and ends them.
fn hold(ctx: &Ctx, mut children: Vec<Child>, secs: u64) -> Result<(), String> {
    let since = Instant::now();
    let mut died = false;
    while since.elapsed() < Duration::from_secs(secs) && ctx.secs(0.3) {
        // All gone: the island's cross can do that, or the card doesn't take the work.
        if children.iter_mut().all(|c| !matches!(c.try_wait(), Ok(None))) {
            died = since.elapsed() < Duration::from_secs(2);
            break;
        }
    }
    for c in &mut children {
        end(c, libc::SIGTERM);
    }
    if died {
        return Err("The NVIDIA card doesn't take the work".into());
    }
    Ok(())
}

pub fn light(ctx: &Ctx) -> Result<(), String> {
    ctx.say("Scales a few pictures");
    hold(ctx, vec![scale(Some(20))?], 30)
}

pub fn full(ctx: &Ctx) -> Result<(), String> {
    ctx.say("Scales as many pictures as it can");
    let mut all = Vec::new();
    for _ in 0..2 {
        match scale(None) {
            Ok(c) => all.push(c),
            Err(e) => {
                all.iter_mut().for_each(|c| end(c, libc::SIGTERM));
                return Err(e);
            }
        }
    }
    hold(ctx, all, 30)
}
