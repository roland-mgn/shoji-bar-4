//! How hard the graphics card worked in the last minute, drawn like the speed of a download.

use crate::gpu_dragon::Pose;
use crate::theme::live_faint;
use anti_webui::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const SLOTS: usize = 64;
/// Half of the dot, which ends where the box it is put in does.
const DOT: f32 = 3.0;
/// How far its light goes past that.
const PAST: f32 = 15.0;
/// Before anything was heard.
const UNKNOWN: f32 = -1.0;

#[derive(ShaderParams, Clone, Copy)]
struct GraphParams {
    slots: [[f32; 4]; SLOTS / 4],
    accent: Color,
    slowed: Color,
    faint: Color,
    flow: f32,
    room: f32,
    id: f32,
}

static GRAPH: Shader<GraphParams> =
    Shader::new("live-gpu-graph", include_str!("shaders/gpu_graph.wgsl"));

pub fn preload() {
    GRAPH.preload();
}

/// A load for each second, by a clock of its own: what is heard comes a little sooner or later each
/// time, and the line should flow evenly.
#[derive(Clone, Debug)]
pub struct Loads {
    /// The newest first. 2 more for one in which the card was slowed down.
    slots: [f32; SLOTS],
    now: f32,
    since: Option<Instant>,
}

impl Default for Loads {
    fn default() -> Self {
        Self {
            slots: [UNKNOWN; SLOTS],
            now: UNKNOWN,
            since: None,
        }
    }
}

impl Loads {
    /// What it is from now on: `load` is 0 to 1.
    pub fn hear(&mut self, load: f32, slowed: bool) {
        self.now = load.clamp(0.0, 1.0) + if slowed { 2.0 } else { 0.0 };
    }

    fn push(&mut self) {
        self.slots.rotate_right(1);
        self.slots[0] = self.now;
    }

    /// Fills it with `seconds` that are over, the oldest first.
    pub fn fill(&mut self, seconds: impl IntoIterator<Item = (f32, bool)>) {
        for (load, slowed) in seconds {
            self.hear(load, slowed);
            self.push();
        }
    }

    /// Goes on to `now`, and says how far that is to the next second. A flat line doesn't move.
    fn flow(&mut self, now: Instant) -> f32 {
        const SECOND: Duration = Duration::from_secs(1);
        let since = *self.since.get_or_insert(now);
        let passed = now.saturating_duration_since(since);
        let whole = passed.as_secs();
        for _ in 0..whole.min(SLOTS as u64) {
            self.push();
        }
        self.since = Some(since + SECOND * whole as u32);
        if self.slots.iter().all(|s| *s <= 0.0) {
            0.0
        } else {
            passed.subsec_nanos() as f32 / 1e9
        }
    }

    fn packed(&self) -> [[f32; 4]; SLOTS / 4] {
        std::array::from_fn(|i| std::array::from_fn(|j| self.slots[i * 4 + j]))
    }
}

/// The graph, filling what it is put in: its light goes down to the end of that. It moves with the
/// dragon, so it asks for no pictures of its own.
pub fn graph(pose: Signal<Pose>, loads: Rc<RefCell<Loads>>, accent: Color, slowed: Color) -> Div {
    let id = crate::ui::shader_id();
    div().mr(-PAST).pointer_events_none().fill(move || {
        pose.with(|_| ());
        let mut loads = loads.borrow_mut();
        let flow = loads.flow(Instant::now());
        GRAPH.params(GraphParams {
            slots: loads.packed(),
            accent,
            slowed,
            faint: live_faint(),
            flow,
            room: DOT + PAST,
            id,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_is_a_second_however_often_it_is_heard() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut l = Loads::default();
        assert_eq!(l.flow(at(0)), 0.0);
        l.hear(0.5, false);
        l.hear(0.7, true);
        assert_eq!(l.flow(at(900)), 0.0);
        assert!((l.flow(at(1250)) - 0.25).abs() < 1e-3);
        assert_eq!(l.slots[..2], [2.7, UNKNOWN]);
        // Late, and nothing new was heard.
        l.hear(0.0, false);
        assert!((l.flow(at(3500)) - 0.5).abs() < 1e-3);
        assert_eq!(l.slots[..4], [0.0, 0.0, 2.7, UNKNOWN]);
        // It flows out, and then nothing moves.
        assert_eq!(l.flow(at(90_500)), 0.0);
    }

    #[test]
    fn the_shader_compiles() {
        anti_webui::wgpu::check_shader(&GRAPH).unwrap();
    }
}
