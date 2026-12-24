//! Pills any script can make: `shoji-bar-4 msg activity json`.

use crate::bar::{self, OURS};
use crate::engine::Ctx;
use serde_json::{Value, json};

/// Shows one, and has it taken back at the end.
fn set(ctx: &Ctx, mut v: Value) -> Result<(), String> {
    v["id"] = json!(format!("{OURS}{}", ctx.id()));
    // Goes by itself too, should all else fail.
    if v.get("ttl").is_none() {
        v["ttl"] = json!(60);
    }
    bar::send_json("activity json", &v).map(drop)
}

fn taken_back(ctx: &Ctx) {
    let id = format!("{OURS}{}", ctx.id());
    ctx.at_end(move || {
        let _ = bar::send(&format!("activity remove {id}"));
    });
}

pub fn text(ctx: &Ctx) -> Result<(), String> {
    taken_back(ctx);
    set(ctx, json!({"title": "Tea is steeping", "trailing": "3m", "icon": "timer",
        "body": "Darjeeling, 90 °C. Take the leaves out after three minutes."}))?;
    ctx.secs(20.0);
    Ok(())
}

pub fn progress(ctx: &Ctx) -> Result<(), String> {
    taken_back(ctx);
    for p in (0..=100).step_by(4) {
        ctx.say(format!("{p}%"));
        set(ctx, json!({"title": "Backing up photos", "icon": "sync", "progress": p,
            "body": format!("{} of 1250 photos", p * 1250 / 100)}))?;
        if !ctx.secs(0.8) {
            return Ok(());
        }
    }
    set(ctx, json!({"title": "Photos are backed up", "icon": "check", "progress": 100,
        "accent": "#7fe0ae", "trailing": "Done"}))?;
    ctx.secs(5.0);
    Ok(())
}

pub fn looks(ctx: &Ctx) -> Result<(), String> {
    taken_back(ctx);
    for (icon, accent, title) in [
        ("flag", "#ff6fb5", "Pink flag"),
        ("terminal", "#9ee37d", "Green terminal"),
        ("camera", "#ffb347", "Orange camera"),
        // Too dark for the glass, which the bar has to make lighter.
        ("bolt", "#101840", "Very dark blue"),
    ] {
        ctx.say(title);
        set(ctx, json!({"title": title, "trailing": icon, "icon": icon, "accent": accent,
            "body": format!("Asked for the color {accent}")}))?;
        if !ctx.secs(5.0) {
            break;
        }
    }
    Ok(())
}

pub fn runs_out(ctx: &Ctx) -> Result<(), String> {
    taken_back(ctx);
    ctx.say("The bar takes it away after 10 seconds");
    set(ctx, json!({"title": "Gone in ten seconds", "trailing": "10s", "icon": "stopwatch", "ttl": 10}))?;
    ctx.secs(12.0);
    Ok(())
}
