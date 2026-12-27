//! shoji-bar-4: a Material 3 Expressive desktop shell for ShojiWM.

mod ai_activities;
mod appinfo;
mod aura;
mod bar;
mod battery_card;
mod brand_icons;
mod browser_bridge;
mod calendar;
mod cargo_builds;
mod cargo_ship;
mod cargo_watch;
mod cc_pages;
mod cc_settings;
mod clipboard;
mod color_picker;
mod control_center;
mod crash;
mod dock;
mod finished;
mod gpu;
mod gpu_dragon;
mod gpu_graph;
mod gpu_island;
mod gpu_stats;
mod inotify;
mod ipc;
mod launcher;
mod liquid;
mod live_activities;
mod live_activity_panel;
mod live_graphs;
mod lock;
mod media_panel;
mod menu;
mod notification_center;
mod notify;
mod now_playing;
mod osd;
mod pacman_watch;
mod pam;
mod panels;
mod placement;
mod pill_stack;
mod player_light;
mod programs;
mod power_dialog;
mod preview;
mod privacy;
mod settings;
mod shell_layer;
mod source_picker;
mod spectrum;
mod steam_watch;
mod stopwatch;
mod system_scrollbars;
mod theme;
mod transfers;
mod ui;
mod user;
mod wallpaper;
mod wm;

use anti_webui::shell::prelude::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("msg") {
        if let Err(e) = ipc::send(&args[1..]) {
            eprintln!("shoji-bar-4: {e}");
            std::process::exit(1);
        }
        return;
    }
    if args.first().map(String::as_str) == Some("pick-source") {
        std::process::exit(source_picker::run_command());
    }
    if args.first().map(String::as_str) == Some("browser-bridge") {
        std::process::exit(browser_bridge::run_host());
    }
    if args.first().map(String::as_str) == Some("ai-hook") {
        let provider = args.get(1).map(String::as_str).unwrap_or("claude-code");
        std::process::exit(ai_activities::run_hook(provider));
    }
    if args.first().map(String::as_str) == Some("preview") {
        if let Err(e) = preview::run(&args[1..]) {
            eprintln!("shoji-bar-4: {e}");
            std::process::exit(1);
        }
        return;
    }
    crash::install();
    let result = Shell::new()
        .namespace("shoji-bar-4")
        .app_id("shoji-bar-4")
        .run(|| {
            ipc::serve();
            theme::install();
            wm::share_theme();
            system_scrollbars::install();
            liquid::preload();
            aura::preload();
            live_graphs::preload();
            cargo_ship::preload();
            gpu_dragon::preload();
            gpu_graph::preload();
            privacy::install();
            transfers::install();
            cargo_builds::install();
            stopwatch::install();
            spectrum::install();
            ai_activities::install();
            live_activities::install();
            shell_layer::open_popups(shell_layer::Wayland);
            osd::install();
            lock::install();
            for_each_output(|output| {
                shell_layer::open_bar(output.clone(), shell_layer::Wayland);
                dock::open(output.clone());
                wallpaper::open(output.clone());
                shell_layer::install_panels(output, shell_layer::Wayland);
            });
        });
    if let Err(e) = result {
        eprintln!("shoji-bar-4: {e}");
        std::process::exit(1);
    }
}
