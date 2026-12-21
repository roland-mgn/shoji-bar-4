//! The "Show scroll bars" setting for the apps of the desktop as well as the shell: GTK 3 and 4
//! through their `gtk.css`, and Qt 5 and 6 through qt5ct and qt6ct's style sheets.
//!
//! Each toolkit gets a file of its own that this writes whenever the setting changes:
//! `shoji-scrollbars.css` next to each `gtk.css` and `qss/shoji-scrollbars.qss` in each qt*ct
//! folder. The file is empty when the scroll bars are shown. It is hooked in once: an `@import` at
//! the top of `gtk.css`, and a path in qt*ct's `stylesheets`. The apps read them as they start.
//! Chromium and Electron apps draw their own scroll bars and are left as they are.

use crate::settings::settings;
use anti_webui::prelude::*;
use std::path::{Path, PathBuf};

const GTK_FILE: &str = "shoji-scrollbars.css";
const QSS_FILE: &str = "shoji-scrollbars.qss";
const HEADER: &str = "/* Written by shoji-bar-4 from Settings > Scrolling; changes here are lost. */\n";

const GTK_HIDDEN: &str = "\
scrollbar,
scrollbar * {
  opacity: 0;
  min-width: 0;
  min-height: 0;
  margin: 0;
  padding: 0;
  border: none;
  background: none;
  box-shadow: none;
}
";

/// 1px and see-through rather than 0px: Qt counts a bar with no width as not visible, and Dolphin's
/// file view passes scrolling through its bar, so it would stop scrolling altogether.
const QSS_HIDDEN: &str = "\
QScrollBar:vertical { width: 1px; margin: 0px; border: none; background: transparent; }
QScrollBar:horizontal { height: 1px; margin: 0px; border: none; background: transparent; }
QScrollBar::handle, QScrollBar::add-line, QScrollBar::sub-line, QScrollBar::add-page, QScrollBar::sub-page { border: none; background: transparent; }
";

/// Writes the files whenever the setting changes, for as long as the shell runs. Call once, from
/// the root.
pub fn install() {
    let shown = memo(|| settings().with(|s| s.show_scrollbars));
    effect(move || {
        let shown = shown.get();
        // Off the UI thread: these are files, some behind symlinks into other folders.
        std::thread::Builder::new()
            .name("system-scrollbars".into())
            .spawn(move || apply(&config_dir(), shown))
            .ok();
    });
}

fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// Writes every toolkit's file under `config` and hooks it in, for the toolkits that are set up.
pub fn apply(config: &Path, shown: bool) {
    for gtk in ["gtk-3.0", "gtk-4.0"] {
        let dir = config.join(gtk);
        if dir.is_dir() {
            let body = if shown { "" } else { GTK_HIDDEN };
            write_if_changed(&dir.join(GTK_FILE), &format!("{HEADER}{body}"));
            hook_gtk(&dir.join("gtk.css"));
        }
    }
    for qt in ["qt5ct", "qt6ct"] {
        let dir = config.join(qt);
        let conf = dir.join(format!("{qt}.conf"));
        if conf.is_file() {
            let qss = dir.join("qss").join(QSS_FILE);
            let body = if shown { "" } else { QSS_HIDDEN };
            let _ = std::fs::create_dir_all(dir.join("qss"));
            write_if_changed(&qss, &format!("{HEADER}{body}"));
            hook_qt(&conf, &qss);
        }
    }
}

fn write_if_changed(path: &Path, text: &str) {
    if std::fs::read_to_string(path).ok().as_deref() != Some(text) {
        // Through a symlink to where it points, as dotfiles keep them.
        let _ = std::fs::write(path, text);
    }
}

/// Puts the `@import` of the file at the top of `gtk.css`, where CSS wants its imports.
fn hook_gtk(css: &Path) {
    let text = std::fs::read_to_string(css).unwrap_or_default();
    if let Some(new) = with_gtk_import(&text) {
        let _ = std::fs::write(css, new);
    }
}

fn with_gtk_import(text: &str) -> Option<String> {
    if text.contains(GTK_FILE) {
        return None;
    }
    Some(format!("@import '{GTK_FILE}';\n{text}"))
}

/// Adds the file to qt*ct's `stylesheets`, in `[Interface]`.
fn hook_qt(conf: &Path, qss: &Path) {
    let Ok(text) = std::fs::read_to_string(conf) else {
        return;
    };
    if let Some(new) = with_style_sheet(&text, &qss.to_string_lossy()) {
        let _ = std::fs::write(conf, new);
    }
}

fn with_style_sheet(text: &str, qss: &str) -> Option<String> {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let Some(start) = lines.iter().position(|l| l.trim() == "[Interface]") else {
        let sep = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
        return Some(format!("{text}{sep}\n[Interface]\nstylesheets={qss}\n"));
    };
    let end = lines[start + 1..]
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .map_or(lines.len(), |i| start + 1 + i);
    match (start + 1..end).find(|&i| lines[i].trim_start().starts_with("stylesheets=")) {
        Some(i) => {
            if lines[i].split(['=', ',']).any(|p| p.trim() == qss) {
                return None;
            }
            let joined = if lines[i].trim_end().ends_with('=') {
                format!("{}{qss}", lines[i].trim_end())
            } else {
                format!("{}, {qss}", lines[i].trim_end())
            };
            lines[i] = joined;
        }
        None => lines.insert(start + 1, format!("stylesheets={qss}")),
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_import_goes_on_top_once() {
        let once = with_gtk_import("@import 'colors.css';\nwindow {}\n").unwrap();
        assert!(once.starts_with("@import 'shoji-scrollbars.css';\n@import 'colors.css';"));
        assert_eq!(with_gtk_import(&once), None);
    }

    #[test]
    fn the_style_sheet_joins_those_there_once() {
        let conf = "[Interface]\nstylesheets=/a.qss\n\n[Fonts]\nx=1\n";
        let once = with_style_sheet(conf, "/b.qss").unwrap();
        assert!(once.contains("stylesheets=/a.qss, /b.qss\n"));
        assert!(once.ends_with("[Fonts]\nx=1\n"));
        assert_eq!(with_style_sheet(&once, "/b.qss"), None);
    }

    #[test]
    fn the_style_sheet_goes_in_its_section() {
        let conf = "[Appearance]\nstyle=kvantum\n\n[Interface]\nx=1\n";
        let once = with_style_sheet(conf, "/b.qss").unwrap();
        assert_eq!(once, "[Appearance]\nstyle=kvantum\n\n[Interface]\nstylesheets=/b.qss\nx=1\n");
    }

    #[test]
    fn the_files_follow_the_setting() {
        let dir = tempfile::tempdir().unwrap();
        let c = dir.path();
        std::fs::create_dir_all(c.join("gtk-4.0")).unwrap();
        std::fs::create_dir_all(c.join("qt6ct")).unwrap();
        std::fs::write(c.join("gtk-4.0/gtk.css"), "window {}\n").unwrap();
        std::fs::write(c.join("qt6ct/qt6ct.conf"), "[Appearance]\nstyle=kvantum\n").unwrap();

        apply(c, false);
        let css = std::fs::read_to_string(c.join("gtk-4.0").join(GTK_FILE)).unwrap();
        assert!(css.contains("opacity: 0"));
        let qss = std::fs::read_to_string(c.join("qt6ct/qss").join(QSS_FILE)).unwrap();
        assert!(qss.contains("width: 1px"));
        assert!(std::fs::read_to_string(c.join("qt6ct/qt6ct.conf")).unwrap().contains(QSS_FILE));
        // Toolkits that aren't set up are left alone.
        assert!(!c.join("gtk-3.0").exists());

        apply(c, true);
        let css = std::fs::read_to_string(c.join("gtk-4.0").join(GTK_FILE)).unwrap();
        assert!(!css.contains("opacity"));
        let gtk = std::fs::read_to_string(c.join("gtk-4.0/gtk.css")).unwrap();
        assert_eq!(gtk.matches(GTK_FILE).count(), 1);
    }
}
