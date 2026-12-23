//! Takes the sound analysis out of the bar's own spectrum.rs, so that the recorder can't differ.
use std::{env, fs, path::Path};

const SPECTRUM: &str = "/home/theowl77/.config/shoji-bar-4/src/spectrum.rs";

/// The item that begins with `start`, to its last bracket or `;`.
fn item<'a>(code: &'a str, start: &str) -> &'a str {
    let at = code.find(start).unwrap_or_else(|| panic!("spectrum.rs has no `{start}` any more"));
    let mut depth = 0;
    for (i, c) in code[at..].char_indices() {
        match c {
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' => {
                depth -= 1;
                if depth == 0 && c == '}' {
                    return &code[at..=at + i];
                }
            }
            ';' if depth == 0 => return &code[at..=at + i],
            _ => {}
        }
    }
    panic!("`{start}` does not end");
}

fn main() {
    println!("cargo:rerun-if-changed={SPECTRUM}");
    println!("cargo:rerun-if-changed=build.rs");
    let code = fs::read_to_string(SPECTRUM).unwrap();
    let parts = ["const SAMPLE_RATE", "const FFT_SIZE", "const HOP_SAMPLES", "const BAND_RANGES_HZ", "fn hann_window", "fn fft_radix2", "fn extract_4_bands"];
    let all: String = parts.iter().map(|p| item(&code, p).to_owned() + "\n\n").collect();
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("spectrum.rs"), format!("use std::f32::consts::PI;\n\n{all}")).unwrap();
}
