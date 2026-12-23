//! The color scheme, made from the settings and moved to smoothly when they change, and the few
//! tokens of Material 3 that the components of `anti_webui_md3e` don't carry.

use crate::settings::{ACCENT_DEFAULT, Settings, TINT_DEFAULT, ThemeMode, settings};
use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use anti_webui_md3e::motion::default_effects;
use anti_webui_md3e::{
    ColorScheme, SchemeOptions, SchemeVariant, set_color_scheme, set_color_scheme_animated,
};
use std::cell::Cell;

pub use anti_webui_md3e::color_scheme as colors;
pub use anti_webui_md3e::typography::TextStyle;

/// The scheme made from one seed in one variant.
fn variant_of_seed(seed: u32, variant: SchemeVariant, dark: bool) -> ColorScheme {
    ColorScheme::from_seed_with(
        rgb(seed),
        SchemeOptions {
            variant,
            dark,
            ..Default::default()
        },
    )
}

/// Where on the way out from the middle of the pad the standard scheme (TonalSpot) is: inside
/// it the colors fade to grey (Monochrome at the middle), outside they get vivid (Vibrant at the
/// edge). The default saturation sits on it, so it gives the look from before the picker.
const TONAL_AT: f32 = 0.6;

/// The scheme made from one seed's hue, as colorful as `sat` (0..1) says. Material's variants each
/// set their own chroma whatever the seed's, so `sat` blends between them instead: the tones,
/// and so the contrast, stay those of a real scheme all the way.
fn scheme_of_seed(seed: u32, sat: f32, dark: bool) -> ColorScheme {
    let tonal = variant_of_seed(seed, SchemeVariant::TonalSpot, dark);
    let sat = sat.clamp(0.0, 1.0);
    if sat < TONAL_AT {
        variant_of_seed(seed, SchemeVariant::Monochrome, dark).lerp(&tonal, sat / TONAL_AT)
    } else if sat > TONAL_AT {
        tonal.lerp(
            &variant_of_seed(seed, SchemeVariant::Vibrant, dark),
            (sat - TONAL_AT) / (1.0 - TONAL_AT),
        )
    } else {
        tonal
    }
}

/// The scheme made from the picker's colors: the first makes the whole scheme, the second (if
/// any) its secondary roles and the third its tertiary ones, each taken from the primary roles of
/// the scheme it alone would make. All are as colorful as `sat`.
pub fn scheme_for(seeds: &[u32], sat: f32, dark: bool) -> ColorScheme {
    let mut scheme = scheme_of_seed(seeds.first().copied().unwrap_or(0x6750a4), sat, dark);
    if let Some(&seed) = seeds.get(1) {
        let other = scheme_of_seed(seed, sat, dark);
        scheme.secondary = other.primary;
        scheme.on_secondary = other.on_primary;
        scheme.secondary_container = other.primary_container;
        scheme.on_secondary_container = other.on_primary_container;
    }
    if let Some(&seed) = seeds.get(2) {
        let other = scheme_of_seed(seed, sat, dark);
        scheme.tertiary = other.primary;
        scheme.on_tertiary = other.on_primary;
        scheme.tertiary_container = other.primary_container;
        scheme.on_tertiary_container = other.on_primary_container;
    }
    scheme
}

/// What the picker is showing while a dot or a slider is held. The shell follows it at once; the
/// settings, and so ShojiWM and the apps, only once it is let go (see [`commit_draft`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorDraft {
    pub hue: f32,
    pub sat: f32,
    pub accent: f32,
    pub tint: f32,
}

impl ColorDraft {
    pub fn of(s: &Settings) -> Self {
        Self {
            hue: s.hue,
            sat: s.sat,
            accent: s.accent,
            tint: s.tint,
        }
    }

    fn apply(self, s: &mut Settings) {
        s.hue = self.hue;
        s.sat = self.sat;
        s.accent = self.accent;
        s.tint = self.tint;
    }
}

thread_local! {
    static DARK: Cell<Option<Memo<bool>>> = const { Cell::new(None) };
    static DRAFT: Cell<Option<Signal<Option<ColorDraft>>>> = const { Cell::new(None) };
}

/// The draft of the picker, `None` while nothing is held.
pub fn draft() -> Signal<Option<ColorDraft>> {
    DRAFT.with(|slot| {
        slot.get().unwrap_or_else(|| {
            let (sig, _) = create_root(|| signal(None::<ColorDraft>));
            slot.set(Some(sig));
            sig
        })
    })
}

/// Changes the draft, starting it from the settings when nothing was held.
pub fn edit_draft(f: impl FnOnce(&mut ColorDraft)) {
    let mut d =
        untrack(|| draft().get()).unwrap_or_else(|| untrack(|| settings().with(ColorDraft::of)));
    f(&mut d);
    draft().set(Some(d));
}

/// Writes the draft to the settings and lets it go.
pub fn commit_draft() {
    if let Some(d) = untrack(|| draft().get()) {
        settings().update(move |s| d.apply(s));
        draft().set(None);
    }
}

/// The settings as the shell shows them now: with the draft over them while one is held.
pub fn shown() -> Settings {
    let mut s = settings().get();
    if let Some(d) = draft().get() {
        d.apply(&mut s);
    }
    s
}

/// The scheme the colors are going to, without the steps on the way there, for what can't follow
/// them as they change (a picture made in a color).
pub fn target_scheme() -> ColorScheme {
    let s = shown();
    scheme_for(&s.seeds(), s.sat, is_dark())
}

/// Whether the scheme is dark now.
pub fn is_dark() -> bool {
    DARK.with(|d| d.get()).is_some_and(|m| m.get())
}

/// How much of the color goes into the glass now, as a factor on the mixes made for the default.
fn accent_factor() -> f32 {
    let a = draft()
        .get()
        .map(|d| d.accent)
        .unwrap_or_else(|| settings().with(|s| s.accent));
    a / ACCENT_DEFAULT
}

/// The tint now (0..1).
fn tint_now() -> f32 {
    draft()
        .get()
        .map(|d| d.tint)
        .unwrap_or_else(|| settings().with(|s| s.tint))
}

/// A mix made for the default accent, at the accent chosen.
pub fn accent_mix(mix: f32) -> f32 {
    (mix * accent_factor()).clamp(0.0, 1.0)
}

/// Where the ice's color goes at either end of the tint, for dark and for light: clear slate
/// glass at 0, near-black or near-white at 1. The same numbers are in ShojiWM's `md3e/theme.ts`
/// and in `sync-shoji-theme`.
const ICE_CLEAR_DARK: u32 = 0x5a6474;
const ICE_DEEP_DARK: u32 = 0x030407;
const ICE_CLEAR_LIGHT: u32 = 0xaab3c0;
const ICE_DEEP_LIGHT: u32 = 0xffffff;
/// How far toward the deep end the tint goes at 1, and toward the clear end at 0.
const ICE_DEEP_REACH: f32 = 0.82;
const ICE_CLEAR_REACH: f32 = 0.6;

/// How much toward the clear end (negative) or the deep end (positive) the ice is moved.
pub fn ice_shift(tint: f32) -> f32 {
    if tint < TINT_DEFAULT {
        -ICE_CLEAR_REACH * (1.0 - tint / TINT_DEFAULT)
    } else {
        ICE_DEEP_REACH * (tint - TINT_DEFAULT) / (1.0 - TINT_DEFAULT)
    }
}

/// A glass fill made for the default tint, moved lighter or darker by the tint chosen. Its alpha
/// stays as it is: a more opaque fill would leave the crystal shaders' band and turn into blur.
pub fn iced(c: Color) -> Color {
    let shift = ice_shift(tint_now());
    let end = rgb(match (shift < 0.0, is_dark()) {
        (true, true) => ICE_CLEAR_DARK,
        (true, false) => ICE_CLEAR_LIGHT,
        (false, true) => ICE_DEEP_DARK,
        (false, false) => ICE_DEEP_LIGHT,
    });
    let t = shift.abs();
    let lerp = |a: f32, b: f32| ((a + (b - a) * t).clamp(0.0, 1.0) * 255.0).round() as u32;
    rgb((lerp(c.r, end.r) << 16) | (lerp(c.g, end.g) << 8) | lerp(c.b, end.b)).with_alpha(c.a)
}

/// The color `t` of the way from `a` to `b`.
pub fn mix_rgb(a: Color, b: Color, t: f32) -> Color {
    let at = |a: f32, b: f32| ((a + (b - a) * t).clamp(0.0, 1.0) * 255.0).round() as u32;
    rgb((at(a.r, b.r) << 16) | (at(a.g, b.g) << 8) | at(a.b, b.b))
}

/// Follows the settings, the picker's draft and the time of day. Call once, from the root.
pub fn install() {
    // The expanding circles of Material: presses brighten and give way instead (`ui::pressable`).
    anti_webui_md3e::components::set_ripples(false);
    let dark = memo(move || match settings().with(|s| s.mode) {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::Auto => {
            let t = local_time(Every::Minute);
            // Widened first: the hour is a u8, and 13 * 60 would wrap.
            let now = t.hour as u16 * 60 + t.minute as u16;
            !settings().with(|s| s.light_at(now))
        }
    });
    DARK.with(|d| d.set(Some(dark)));

    let seeds = memo(|| {
        let s = shown();
        (s.seeds(), s.sat)
    });
    let first = Cell::new(true);
    effect(move || {
        let (seeds, sat) = seeds.get();
        let scheme = scheme_for(&seeds, sat, dark.get());
        if first.replace(false) {
            set_color_scheme(scheme);
        } else if draft().with(Option::is_some) {
            // Dragging: follow the pointer, without springing behind it.
            set_color_scheme(scheme);
        } else {
            set_color_scheme_animated(scheme, default_effects());
        }
    });
}

/// The shadows of an elevation level of Material 3 (0 to 5): a key light and an ambient one.
pub fn elevation(level: u8) -> Vec<BoxShadow> {
    let (key, ambient) = match level {
        0 => return Vec::new(),
        1 => ((1.0, 2.0, 0.0), (1.0, 3.0, 1.0)),
        2 => ((1.0, 2.0, 0.0), (2.0, 6.0, 2.0)),
        3 => ((1.0, 3.0, 0.0), (4.0, 8.0, 3.0)),
        4 => ((2.0, 3.0, 0.0), (6.0, 10.0, 4.0)),
        _ => ((4.0, 4.0, 0.0), (8.0, 12.0, 6.0)),
    };
    let shadow = |(y, blur, spread): (f32, f32, f32), alpha: f32| BoxShadow {
        offset_x: 0.0,
        offset_y: y,
        blur,
        spread,
        color: rgba(0x00000000).with_alpha(alpha),
        inset: false,
    };
    vec![shadow(key, 0.30), shadow(ambient, 0.15)]
}

/// Crisp 1px inset icy glass rim and light drop shadow safe under `LAYER_ICE_MASK`.
pub fn glass_shadows(drop_alpha: f32) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            offset_x: 0.0,
            offset_y: 0.0,
            blur: 0.0,
            spread: 1.0,
            color: rgba(0xf4fbff00).with_alpha(0.56),
            inset: true,
        },
        BoxShadow {
            offset_x: 0.0,
            offset_y: 2.0,
            blur: 8.0,
            spread: 0.0,
            color: rgba(0x00000000).with_alpha(drop_alpha),
            inset: false,
        },
    ]
}

/// Blends `base` toward `accent` by `mix` (0..1) and applies `alpha` for vibrant crystal surfaces.
pub fn glass_tint(base: Color, accent: Color, mix: f32, alpha: f32) -> Color {
    let t = mix.clamp(0.0, 1.0);
    let lerp = |a: f32, b: f32| ((a + (b - a) * t).clamp(0.0, 1.0) * 255.0).round() as u32;
    rgb((lerp(base.r, accent.r) << 16) | (lerp(base.g, accent.g) << 8) | lerp(base.b, accent.b))
        .with_alpha(alpha)
}

/// Bright, vibrant translucent tint for floating Crystal Ice pills (bar, dock, OSD).
pub fn pill_bg(alpha_dark: f32) -> Color {
    let c = colors();
    if is_dark() {
        iced(glass_tint(
            c.surface_container,
            c.primary,
            accent_mix(0.24),
            alpha_dark,
        ))
    } else {
        iced(glass_tint(
            rgb(0xffffff),
            c.primary_container,
            accent_mix(0.30),
            (alpha_dark + 0.08).min(0.65),
        ))
    }
}

/// Outer panel fill for iced menus (stays in the `[0.27, 0.56)` crystal ice band).
pub fn frosted_panel_bg() -> Color {
    let c = colors();
    if is_dark() {
        iced(glass_tint(
            c.surface_container,
            c.primary,
            accent_mix(0.16),
            0.36,
        ))
    } else {
        iced(glass_tint(
            rgb(0xffffff),
            c.primary_container,
            accent_mix(0.26),
            0.36,
        ))
    }
}

/// Mode-aware translucent inner card fill (pushes combined alpha above `0.56` for smooth frosted blur).
pub fn frosted_card_bg() -> Color {
    if is_dark() {
        iced(rgba(0x22283600).with_alpha(0.42))
    } else {
        iced(rgba(0xf6f9ff00).with_alpha(0.52))
    }
}

/// Mode-aware inner tile/search/keycap/notification fill (pushes combined alpha above `0.56` for smooth frosted blur).
pub fn frosted_subcard_bg() -> Color {
    if is_dark() {
        iced(rgba(0x2a314200).with_alpha(0.44))
    } else {
        iced(rgba(0xffffff00).with_alpha(0.56))
    }
}

/// Sub-elements layered inside an already-frosted card, avoiding double-darkening.
pub fn frosted_nested_bg() -> Color {
    if is_dark() {
        rgba(0xffffff00).with_alpha(0.08)
    } else {
        rgba(0xffffff00).with_alpha(0.40)
    }
}

/// Crisp edge hairline separating layered frosted cards from the iced menu glass.
pub fn frosted_border() -> Color {
    if is_dark() {
        rgba(0xeaf4ff00).with_alpha(0.18)
    } else {
        rgba(0xffffff00).with_alpha(0.72)
    }
}

/// Crisp 1px inset crystal rim and halo-free drop shadow matching floating pills.
pub fn frosted_panel_shadows() -> Vec<BoxShadow> {
    glass_shadows(0.20)
}

/// Unified ~42% alpha fill for Crystal Ice context menus (stays in `[0.295, 0.525]` Voronoi ice band).
pub fn crystal_menu_bg() -> Color {
    let c = colors();
    if is_dark() {
        iced(glass_tint(
            c.surface_container,
            c.primary,
            accent_mix(0.16),
            0.42,
        ))
    } else {
        iced(glass_tint(
            rgb(0xffffff),
            c.primary_container,
            accent_mix(0.26),
            0.42,
        ))
    }
}

/// Translucent M3 primary hover/open-submenu pill over Crystal Ice menus.
pub fn crystal_menu_hover() -> Color {
    colors()
        .primary
        .with_alpha(if is_dark() { 0.26 } else { 0.22 })
}

/// 1px inset group divider hairline inside a unified Crystal Ice menu card.
pub fn crystal_menu_separator() -> Color {
    colors()
        .on_surface
        .with_alpha(if is_dark() { 0.12 } else { 0.10 })
}

/// The colors of the Live Activities: the same in the light and the dark mode, since their glass is
/// always dark.
pub const LIVE_BLUE: u32 = 0x8ecbff;
/// Something waits for an answer, or is held.
pub const LIVE_ASK: u32 = 0xffc069;
pub const LIVE_DONE: u32 = 0x7fe0ae;
pub const LIVE_FAIL: u32 = 0xff8590;
pub const PAC_YELLOW: u32 = 0xffd84d;

/// The sheet of dark glass an island is.
pub const GLASS: u32 = 0x0b0e14;
/// ShojiWM blurs what is behind a layer where that is at least 0.46 opaque
/// (`layer-frost-mask.frag`), so the glass has to be over that and its shadow under 0.24.
pub const GLASS_ALPHA: f32 = 0.52;
pub const GLASS_SHADOW: f32 = 0.18;

/// Text and glyphs on the glass.
pub fn live_fg() -> Color {
    Color::WHITE
}

/// What says less than the rest of a row.
pub fn live_muted() -> Color {
    Color::WHITE.with_alpha(0.62)
}

/// The part of a line or graph that is still to come.
pub fn live_faint() -> Color {
    Color::WHITE.with_alpha(0.16)
}

/// The pills of the bar: opaque, as glass on the bar's glass would be hard to read.
pub fn live_pill_bg() -> Color {
    rgb(0x0d1017)
}

pub fn live_pill_shadows() -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            spread: 1.0,
            color: Color::WHITE.with_alpha(0.12),
            inset: true,
            ..Default::default()
        },
        BoxShadow {
            offset_y: 2.0,
            blur: 8.0,
            color: Color::BLACK.with_alpha(0.30),
            ..Default::default()
        },
    ]
}

/// A color as `0xRRGGBB`.
pub fn hex_of(c: Color) -> u32 {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (byte(c.r) << 16) | (byte(c.g) << 8) | byte(c.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_glass_of_an_island_is_blurred_behind() {
        // `mask_low` and `mask_high` of `LAYER_ISLAND_FROST` in ShojiWM's `index.tsx`.
        const { assert!(GLASS_SHADOW < 0.24 && GLASS_ALPHA > 0.46) };
    }
}
