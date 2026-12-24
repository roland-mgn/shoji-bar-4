//! How long what is over stays in its pill: long enough to open the file or run the program without
//! a rush, and once it has been looked at not much longer.

use crate::live_activities::visible_activities;
use crate::panels::{self, LiveTarget};
use anti_webui::prelude::*;
use std::cell::Cell;
use std::time::{Duration, Instant};

/// How long it stays if nobody opens the pill.
const STAYS: Duration = Duration::from_secs(20);
/// How long it stays after its island was closed.
const AFTER_SEEN: Duration = Duration::from_secs(4);

/// When something goes that ended at `ended`, or `None` as long as its island is open.
fn leaves_at(ended: Instant, open: bool, closed: Option<Instant>) -> Option<Instant> {
    if open {
        return None;
    }
    Some(match closed.filter(|c| *c >= ended) {
        Some(closed) => closed + AFTER_SEEN,
        None => ended + STAYS,
    })
}

/// Whether the island of a pill is open, or the one of the pills there is no room for with it in.
fn is_open(pill: &str) -> bool {
    match panels::open_live_target() {
        Some(LiveTarget::Activity(id)) => id == pill,
        Some(LiveTarget::Overflow(from)) => {
            untrack(|| visible_activities().iter().skip(from).any(|a| a.id == pill))
        }
        None => false,
    }
}

/// Has `remove` take away what is over in `pill` once its time has come. `ended` says what that is,
/// and since when.
pub fn install(
    pill: &'static str,
    ended: impl Fn() -> Vec<(String, Instant)> + 'static,
    remove: impl Fn(&str) + Copy + 'static,
) {
    create_root(move || {
        let open = memo(move || is_open(pill));
        let closed = signal(None);
        let was_open = Cell::new(false);
        effect(move || {
            let open = open.get();
            if was_open.replace(open) && !open {
                closed.set(Some(Instant::now()));
            }
        });
        let ended = memo(ended);
        effect(move || {
            let (open, closed) = (open.get(), closed.get());
            let next = ended.with(|l| {
                l.iter()
                    .filter_map(|(id, t)| Some((leaves_at(*t, open, closed)?, id.clone())))
                    .min()
            });
            let Some((at, id)) = next else { return };
            // Cancelled with this run, when any of that changes. The one after it is next then.
            set_timeout(at.saturating_duration_since(Instant::now()), move || {
                remove(&id)
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_waits_to_be_seen_and_then_a_moment() {
        let end = Instant::now();
        let at = |s| end + Duration::from_secs(s);
        assert_eq!(leaves_at(end, false, None), Some(at(20)));
        // Never under someone's eyes, however long that is.
        assert_eq!(leaves_at(end, true, None), None);
        assert_eq!(leaves_at(end, true, Some(at(2))), None);
        assert_eq!(leaves_at(end, false, Some(at(5))), Some(at(9)));
        assert_eq!(leaves_at(end, false, Some(at(90))), Some(at(94)));
        // The island was closed before this one was over.
        let before = end.checked_sub(Duration::from_secs(1)).unwrap();
        assert_eq!(leaves_at(end, false, Some(before)), Some(at(20)));
    }
}
