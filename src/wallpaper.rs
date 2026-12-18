//! The wallpaper behind everything, when one is chosen. A new one fades in over the old one and
//! settles from a slight zoom; the colors of the shell can come from it.

use crate::menu::{CrystalMenuItem, CrystalMenuStyle, crystal_item, crystal_menu_at};
use crate::control_center::{Page, open_at_output};
use crate::settings::{ThemeMode, settings};
use anti_webui::core::geometry::RectI;
use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use anti_webui_md3e::icons;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Where the pictures offered in the Control Center are.
pub fn directory() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Pictures/wallpapers")
}

/// The pictures in [`directory`], by name.
pub fn pictures() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(directory())
        .map(|dir| {
            dir.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        matches!(e.to_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp")
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

pub fn open(output: Output) {
    let output_name = output.name.clone();
    open_layer(
        LayerOptions::background()
            .output(&output)
            .namespace("shoji-bar-4-wallpaper"),
        move || view(output_name),
    );
}

fn spawn_terminal() {
    let _ = Command::new("ghostty")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

pub fn desktop_menu_groups(output: &str, dark: bool) -> Vec<Vec<CrystalMenuItem>> {
    let out_settings = output.to_owned();
    let out_display = output.to_owned();
    let out_qs = output.to_owned();
    vec![
        vec![crystal_item("Open Terminal")
            .icon(icons::TERMINAL)
            .on_click(spawn_terminal)],
        vec![
            crystal_item("Wallpaper & Style")
                .icon(icons::PALETTE)
                .on_click(move || open_at_output(&out_settings, Page::Settings)),
            crystal_item("Display & HDR")
                .icon(icons::MONITOR)
                .on_click(move || open_at_output(&out_display, Page::Display)),
            crystal_item(if dark {
                "Switch to Light Mode"
            } else {
                "Switch to Dark Mode"
            })
            .icon(if dark {
                icons::LIGHT_MODE
            } else {
                icons::DARK_MODE
            })
            .on_click(move || {
                let next = if crate::theme::is_dark() {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                };
                settings().update(|s| s.mode = next);
            }),
        ],
        vec![crystal_item("Quick Settings")
            .icon(icons::TUNE)
            .on_click(move || open_at_output(&out_qs, Page::Main))],
    ]
}

fn view(output_name: String) -> Div {
    let current = memo(|| settings().with(|s| s.wallpaper.clone()));
    let at = signal(None::<RectI>);
    div()
        .size_full()
        .relative()
        .overflow_hidden()
        .dyn_style(|s| s.bg(crate::theme::colors().surface_dim))
        .on_pointer_down(move |e| {
            if e.button == Some(PointerButton::Secondary) {
                at.set(Some(RectI::new(
                    e.position.x as i32,
                    e.position.y as i32,
                    1,
                    1,
                )));
            }
        })
        .child(
            for_each(
                move || current.get().into_iter().collect::<Vec<_>>(),
                |p| p.clone(),
                |path| {
                    img(path)
                        .absolute()
                        .inset(0.0)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                },
            )
            .appear()
            .enter(|s| s.opacity(0.0_f32).scale(1.06_f32))
            .exit(|s| s.opacity(0.0_f32))
            .transition(Transition::ms(1100).cubic_bezier(0.2, 0.0, 0.0, 1.0)),
        )
        .child(crystal_menu_at(
            at,
            move || desktop_menu_groups(&output_name, crate::theme::is_dark()),
            CrystalMenuStyle::new()
                .placement(Placement::BelowStart)
                .gap(0)
                .modal(),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_menu_has_three_action_groups() {
        let dark_groups = desktop_menu_groups("DP-2", true);
        assert_eq!(dark_groups.len(), 3);
        assert_eq!(dark_groups[0].len(), 1);
        assert_eq!(dark_groups[1].len(), 3);
        assert_eq!(dark_groups[2].len(), 1);

        let light_groups = desktop_menu_groups("DP-2", false);
        assert_eq!(light_groups.len(), 3);
    }
}
