//! A notification with progress in it, as many programs send for their own downloads.

use crate::engine::Ctx;
use std::collections::HashMap;
use zbus::blocking::Connection;
use zbus::zvariant::Value;

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

pub fn progress(ctx: &Ctx) -> Result<(), String> {
    let bus = |e: zbus::Error| format!("The notification can't be sent: {e}");
    let conn = Connection::session().map_err(bus)?;
    let mut id = 0u32;
    let mut p = 0;
    while p <= 100 {
        let hints = HashMap::from([("value", Value::from(p))]);
        let none: Vec<&str> = Vec::new();
        id = conn
            .call_method(
                Some(NAME),
                PATH,
                Some(NAME),
                "Notify",
                &("Activity Lab", id, "", "Updating the star map",
                  format!("{} of 40 constellations", p * 40 / 100), none, hints, 0i32),
            )
            .and_then(|m| m.body().deserialize())
            .map_err(bus)?;
        if p == 0 {
            let (conn, id) = (conn.clone(), id);
            ctx.at_end(move || {
                let _ = conn.call_method(Some(NAME), PATH, Some(NAME), "CloseNotification", &(id,));
            });
        }
        ctx.say(format!("{p}%"));
        if !ctx.secs(0.7) {
            return Ok(());
        }
        p += 5;
    }
    ctx.secs(6.0);
    Ok(())
}
