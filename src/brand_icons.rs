//! The marks of the AI assistants and the islands' own small glyphs, as single-color shapes that
//! take the color of the text around them. Only Antigravity and Gemini have colors of their own.
//! The brand shapes are in `assets/brands`; NVIDIA's is from Simple Icons (CC0).

use crate::ai_activities::AiProvider;
use anti_webui::prelude::*;

static ANTIGRAVITY_COLORS: &[u8] = include_bytes!("../assets/brands/antigravity.png");

/// A shape in a square view box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    file: &'static str,
}

macro_rules! brands {
    ($($name:ident = $file:literal;)*) => {
        $(pub const $name: Glyph = Glyph { file: include_str!(concat!("../assets/brands/", $file)) };)*
        #[cfg(test)]
        const BRANDS: &[Glyph] = &[$($name),*];
    };
}

brands! {
    CLAUDE = "claude.svg";
    CLAUDE_CODE = "claude-code.svg";
    ANTIGRAVITY = "antigravity.svg";
    OPENAI = "openai.svg";
    CODEX = "codex.svg";
    GEMINI = "gemini.svg";
    SPARK = "spark.svg";
    NVIDIA = "nvidia.svg";
}

macro_rules! glyphs {
    ($($name:ident = $path:literal;)*) => {
        $(pub const $name: Glyph = Glyph {
            file: concat!(r#"<svg viewBox="0 0 24 24"><path d=""#, $path, r#""/></svg>"#),
        };)*
        #[cfg(test)]
        const GLYPHS: &[Glyph] = &[$($name),*];
    };
}

// Rounded and solid, on a 24-unit square.
glyphs! {
    PLAY = "M7 5.2C7 3.6 8.7 2.7 10 3.5L20.4 10.3C21.6 11.1 21.6 12.9 20.4 13.7L10 20.5C8.7 21.3 7 20.4 7 18.8Z";
    PAUSE = "M7.5 3.5H8.5A2 2 0 0 1 10.5 5.5V18.5A2 2 0 0 1 8.5 20.5H7.5A2 2 0 0 1 5.5 18.5V5.5A2 2 0 0 1 7.5 3.5ZM15.5 3.5H16.5A2 2 0 0 1 18.5 5.5V18.5A2 2 0 0 1 16.5 20.5H15.5A2 2 0 0 1 13.5 18.5V5.5A2 2 0 0 1 15.5 3.5Z";
    NEXT = "M1.5 7.2C1.5 5.8 3 5 4.2 5.8L11.2 10.3V7.2C11.2 5.8 12.7 5 13.9 5.8L21.4 10.6C22.4 11.3 22.4 12.7 21.4 13.4L13.9 18.2C12.7 19 11.2 18.2 11.2 16.8V13.7L4.2 18.2C3 19 1.5 18.2 1.5 16.8Z";
    PREVIOUS = "M22.5 7.2C22.5 5.8 21 5 19.8 5.8L12.8 10.3V7.2C12.8 5.8 11.3 5 10.1 5.8L2.6 10.6C1.6 11.3 1.6 12.7 2.6 13.4L10.1 18.2C11.3 19 12.8 18.2 12.8 16.8V13.7L19.8 18.2C21 19 22.5 18.2 22.5 16.8Z";
    CLOSE = "M6.7 5.3A1 1 0 0 0 5.3 6.7L10.6 12 5.3 17.3A1 1 0 0 0 6.7 18.7L12 13.4 17.3 18.7A1 1 0 0 0 18.7 17.3L13.4 12 18.7 6.7A1 1 0 0 0 17.3 5.3L12 10.6Z";
    FOLDER = "M5 4.5H9.2C9.9 4.5 10.5 4.8 11 5.3L12.4 6.8H19A2.6 2.6 0 0 1 21.6 9.4V17A2.6 2.6 0 0 1 19 19.6H5A2.6 2.6 0 0 1 2.4 17V7.1A2.6 2.6 0 0 1 5 4.5Z";
    CHECK = "M20.3 6.3A1.2 1.2 0 0 1 20.3 8L10.6 17.7A1.2 1.2 0 0 1 8.9 17.7L3.9 12.7A1.2 1.2 0 0 1 5.6 11L9.75 15.1 18.6 6.3A1.2 1.2 0 0 1 20.3 6.3Z";
    ARROW_DOWN = "M12 3.4A1.2 1.2 0 0 1 13.2 4.6V13.6L16.5 10.4A1.2 1.2 0 0 1 18.2 12.1L12.85 17.3A1.2 1.2 0 0 1 11.15 17.3L5.8 12.1A1.2 1.2 0 0 1 7.5 10.4L10.8 13.6V4.6A1.2 1.2 0 0 1 12 3.4ZM6 19.2H18A1.1 1.1 0 0 1 18 21.4H6A1.1 1.1 0 0 1 6 19.2Z";
    MIC = "M12 2.5A3.6 3.6 0 0 1 15.6 6.1V11.4A3.6 3.6 0 0 1 8.4 11.4V6.1A3.6 3.6 0 0 1 12 2.5ZM5.9 10.4A1 1 0 0 1 6.9 11.4A5.1 5.1 0 0 0 17.1 11.4A1 1 0 0 1 19.1 11.4A7.1 7.1 0 0 1 13 18.4V20.5A1 1 0 0 1 11 20.5V18.4A7.1 7.1 0 0 1 4.9 11.4A1 1 0 0 1 5.9 10.4Z";
    CAMERA = "M4.8 6H13.2A2.6 2.6 0 0 1 15.8 8.6V15.4A2.6 2.6 0 0 1 13.2 18H4.8A2.6 2.6 0 0 1 2.2 15.4V8.6A2.6 2.6 0 0 1 4.8 6ZM17.2 10.6L20.3 8.2C21 7.7 22 8.2 22 9.1V14.9C22 15.8 21 16.3 20.3 15.8L17.2 13.4Z";
    SCREEN = "M4.8 4H19.2A2.6 2.6 0 0 1 21.8 6.6V14.4A2.6 2.6 0 0 1 19.2 17H4.8A2.6 2.6 0 0 1 2.2 14.4V6.6A2.6 2.6 0 0 1 4.8 4ZM8.5 18.8H15.5A1 1 0 0 1 15.5 20.8H8.5A1 1 0 0 1 8.5 18.8Z";
    VOLUME = "M11 4.9V19.1C11 20.2 9.7 20.8 8.9 20L5 16.4H3.6A1.6 1.6 0 0 1 2 14.8V9.2A1.6 1.6 0 0 1 3.6 7.6H5L8.9 4C9.7 3.2 11 3.8 11 4.9ZM14.6 8.1A1 1 0 0 1 16 8.1A5.5 5.5 0 0 1 16 15.9A1 1 0 0 1 14.6 14.5A3.5 3.5 0 0 0 14.6 9.5A1 1 0 0 1 14.6 8.1ZM17.6 5.1A1 1 0 0 1 19 5.1A9.8 9.8 0 0 1 19 18.9A1 1 0 0 1 17.6 17.5A7.8 7.8 0 0 0 17.6 6.5A1 1 0 0 1 17.6 5.1Z";
    MUTED = "M11 4.9V19.1C11 20.2 9.7 20.8 8.9 20L5 16.4H3.6A1.6 1.6 0 0 1 2 14.8V9.2A1.6 1.6 0 0 1 3.6 7.6H5L8.9 4C9.7 3.2 11 3.8 11 4.9ZM15.7 8.3A1 1 0 0 0 14.3 9.7L16.6 12 14.3 14.3A1 1 0 0 0 15.7 15.7L18 13.4 20.3 15.7A1 1 0 0 0 21.7 14.3L19.4 12 21.7 9.7A1 1 0 0 0 20.3 8.3L18 10.6Z";
    CHIP = "M7.6 5H16.4A2.6 2.6 0 0 1 19 7.6V16.4A2.6 2.6 0 0 1 16.4 19H7.6A2.6 2.6 0 0 1 5 16.4V7.6A2.6 2.6 0 0 1 7.6 5ZM9 9V15H15V9ZM8 1.8H9.6V4H8ZM14.4 1.8H16V4H14.4ZM8 20H9.6V22.2H8ZM14.4 20H16V22.2H14.4ZM1.8 8H4V9.6H1.8ZM1.8 14.4H4V16H1.8ZM20 8H22.2V9.6H20ZM20 14.4H22.2V16H20Z";
    BOLT = "M13.6 2.4L5 13.2C4.5 13.9 5 14.8 5.8 14.8H10.6L9.4 21.4C9.2 22.4 10.4 23 11 22.2L19.6 11.2C20.1 10.5 19.6 9.6 18.8 9.6H14L15.2 3.2C15.4 2.2 14.2 1.6 13.6 2.4Z";
    LEAF = "M20.8 3.2C21 3.2 21.2 3.4 21.2 3.6C21.6 12.5 17.6 18.6 10.6 18.6C9 18.6 7.6 18.2 6.6 17.5L4.7 20.9A1 1 0 0 1 2.9 19.9C5.4 15.2 8.8 11.7 13.6 9.6C8.9 10.8 5.9 13.2 4.3 16C3.5 14.8 3.2 13.4 3.4 11.9C4.1 6.3 11.3 4.9 20.8 3.2Z";
    STOP = "M7.4 5H16.6A2.4 2.4 0 0 1 19 7.4V16.6A2.4 2.4 0 0 1 16.6 19H7.4A2.4 2.4 0 0 1 5 16.6V7.4A2.4 2.4 0 0 1 7.4 5Z";
    REPLAY = "M12 4.4A7.6 7.6 0 1 1 4.7 9.9A1.1 1.1 0 0 1 6.8 10.5A5.4 5.4 0 1 0 12 6.6V8.4C12 9.2 11.1 9.7 10.4 9.2L6.5 6.4C6 6 6 5.2 6.5 4.8L10.4 2C11.1 1.5 12 2 12 2.8Z";
    OPEN = "M7 4.2H10.2A1.1 1.1 0 0 1 10.2 6.4H7A.8 .8 0 0 0 6.2 7.2V17A.8 .8 0 0 0 7 17.8H16.8A.8 .8 0 0 0 17.6 17V13.8A1.1 1.1 0 0 1 19.8 13.8V17A3 3 0 0 1 16.8 20H7A3 3 0 0 1 4 17V7.2A3 3 0 0 1 7 4.2ZM14 3.4H19.5A1.1 1.1 0 0 1 20.6 4.5V10A1.1 1.1 0 0 1 18.4 10V7.2L12.3 13.3A1.1 1.1 0 0 1 10.7 11.7L16.8 5.6H14A1.1 1.1 0 0 1 14 3.4Z";
    COPY = "M9.4 2.8H17.6A2.6 2.6 0 0 1 20.2 5.4V14.6A2.6 2.6 0 0 1 17.6 17.2H9.4A2.6 2.6 0 0 1 6.8 14.6V5.4A2.6 2.6 0 0 1 9.4 2.8ZM4.8 7.2V16.2A3 3 0 0 0 7.8 19.2H15.6A2.6 2.6 0 0 1 13.4 21.2H6.4A3.6 3.6 0 0 1 2.8 17.6V9.4A2.6 2.6 0 0 1 4.8 7.2Z";
    NOTE = "M19.5 3.9V15.6A3.3 3.3 0 1 1 17.4 12.5V7.6L9.6 9.3V17.9A3.3 3.3 0 1 1 7.5 14.8V6.4C7.5 5.7 8 5.1 8.7 5L18 2.9C18.8 2.7 19.5 3.2 19.5 3.9Z";
}

impl AiProvider {
    pub fn glyph(&self) -> Glyph {
        match self {
            Self::Antigravity => ANTIGRAVITY,
            Self::ClaudeCode => CLAUDE_CODE,
            Self::ClaudeDesktop | Self::ClaudeWeb => CLAUDE,
            Self::Codex => CODEX,
            Self::ChatGptWeb => OPENAI,
            Self::GeminiWeb => GEMINI,
            Self::Custom(_) => SPARK,
        }
    }
}

impl Glyph {
    fn view_box(self) -> [f32; 4] {
        let mut out = [0.0, 0.0, 24.0, 24.0];
        if let Some(raw) = between(self.file, "viewBox=\"", "\"") {
            for (slot, v) in out.iter_mut().zip(raw.split_whitespace()) {
                if let Ok(v) = v.parse() {
                    *slot = v;
                }
            }
        }
        out
    }

    fn path(self) -> &'static str {
        between(self.file, "<path d=\"", "\"").unwrap_or("")
    }

    /// `size` across, in the color of the text.
    pub fn view(self, size: f32) -> Div {
        let [x, y, w, h] = self.view_box();
        if self == ANTIGRAVITY {
            // Blurred lights behind a mask, which only a picture of them can show.
            return div()
                .size(size)
                .flex_none()
                .child(img(ImageSource::Static(ANTIGRAVITY_COLORS)).size(size));
        }
        if self == GEMINI {
            // Blue, with a light of another color from each of the three other points.
            let shape = |paint: SvgPaint| svg::path(self.path()).fill(paint);
            let light = |[x1, y1, x2, y2]: [f32; 4], end: f32, c: u32| {
                Gradient::linear(x1, y1, x2, y2)
                    .units(GradientUnits::UserSpace)
                    .stop(0.0, rgb(c))
                    .stop(end, rgb(c).with_alpha(0.0))
                    .into()
            };
            return div().size(size).flex_none().child(
                svg()
                    .w(size)
                    .h(size)
                    .view_box(x, y, w, h)
                    .child(shape(rgb(0x3186ff).into()))
                    .child(shape(light([7.0, 15.5, 11.0, 12.0], 1.0, 0x08b962)))
                    .child(shape(light([8.0, 5.5, 11.5, 11.0], 1.0, 0xf94543)))
                    .child(shape(light([3.5, 13.5, 17.5, 12.0], 0.46, 0xfabc12))),
            );
        }
        // Holes are drawn the other way round or inside of what they cut.
        div().size(size).flex_none().child(
            svg().w(size).h(size).view_box(x, y, w, h).child(
                svg::path(self.path())
                    .fill_current()
                    .fill_rule(if self == CHIP {
                        FillRule::EvenOdd
                    } else {
                        FillRule::NonZero
                    }),
            ),
        )
    }
}

fn between(s: &'static str, from: &str, to: &str) -> Option<&'static str> {
    let rest = &s[s.find(from)? + from.len()..];
    Some(&rest[..rest.find(to)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_is_one_flat_shape() {
        for g in BRANDS.iter().chain(GLYPHS) {
            assert!(g.path().starts_with('M'), "no path in {}", g.file);
            assert_eq!(g.file.matches("<path").count(), 1);
            assert!(!g.file.contains("Gradient") && !g.file.contains("fill=\""));
            let [_, _, w, h] = g.view_box();
            assert!(w > 0.0 && w == h, "not square: {w} {h}");
        }
    }
}
