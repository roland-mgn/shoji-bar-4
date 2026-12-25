//! What is playing: finding covers, and the player of the Live Activity islands.

use crate::now_playing::is_placeholder;
use crate::panels::close;
use crate::theme::TextStyle;
use crate::ui::*;
use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::Duration;
use url::Url;

/// `1:05`, `1:02:03`.
fn clock(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Downloads run outside the UI thread, with finite time and memory budgets.
const ART_LIMIT: u64 = 10 * 1024 * 1024;
static ART_CLIENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into()
});

/// How to locate cover artwork for a media player: prefer `mpris:artUrl`, falling back to
/// a YouTube / YouTube Music thumbnail extracted from `xesam:url` (for browsers like Zen/Firefox
/// that omit `mpris:artUrl` on `music.youtube.com`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ArtQuery {
    pub art_url: Option<String>,
    pub page_url: Option<String>,
}

impl ArtQuery {
    fn cache_key(&self) -> String {
        format!(
            "{}|{}",
            self.art_url.as_deref().unwrap_or(""),
            self.page_url.as_deref().unwrap_or("")
        )
    }
}

pub(crate) fn art_query_for(p: &Player) -> Option<ArtQuery> {
    let art_url = p.art_url.clone().filter(|u| !u.is_empty());
    let page_url = p.url.clone().filter(|u| !u.is_empty());
    if art_url.is_none() && page_url.is_none() {
        return None;
    }
    Some(ArtQuery { art_url, page_url })
}

/// Strips leading browser notification counters like `"(1637) "` and trims whitespace.
pub(crate) fn clean_media_title(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('(')
        && let Some(close) = rest.find(')')
        && close > 0
        && rest[..close].bytes().all(|b| b.is_ascii_digit())
    {
        let after = rest[close + 1..].trim_start();
        if !after.is_empty() {
            return after.to_owned();
        }
    }
    trimmed.to_owned()
}

/// A title as it is shown: the name of the site after it says nothing the cover doesn't.
pub(crate) fn shown_title(raw: &str) -> String {
    let title = clean_media_title(raw);
    [" - YouTube", " | YouTube Music", " - YouTube Music"]
        .iter()
        .find_map(|site| title.strip_suffix(site))
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .unwrap_or(title)
}

/// Canonical comparison key for matching MPRIS titles with PipeWire `media.name` values.
pub(crate) fn normalize_media_title(raw: &str) -> String {
    clean_media_title(raw)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[derive(Clone, Copy)]
pub(crate) struct MediaSourceHint {
    pub accent: Option<Color>,
}

/// Recognizes common web media services from tab/media titles so secondary audio streams get a
/// crisp branded accent and icon even before artwork is cached.
pub(crate) fn media_source_hint(title: &str) -> MediaSourceHint {
    let lower = title.trim().to_ascii_lowercase();
    if lower.ends_with("| youtube music") || lower.ends_with("- youtube music") {
        MediaSourceHint {
            accent: Some(rgb(0xff4d6d)),
        }
    } else if lower.ends_with("- youtube") || lower.ends_with("| youtube") {
        MediaSourceHint {
            accent: Some(rgb(0xff5252)),
        }
    } else {
        MediaSourceHint { accent: None }
    }
}

const ART_HISTORY_CAP: usize = 64;

thread_local! {
    /// Reactive LRU mapping normalized media titles -> last seen `ArtQuery` from MPRIS so
    /// secondary browser tabs (PipeWire-only when Firefox/Zen shifts its single MPRIS slot)
    /// retain their exact album art / YouTube thumbnail.
    static ART_HISTORY: Cell<Option<Signal<VecDeque<(String, ArtQuery)>>>> = const { Cell::new(None) };
}

fn art_history_path() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .map(|d| d.join("shoji-bar-4/media-art-history.json"))
}

fn load_art_history_disk() -> VecDeque<(String, ArtQuery)> {
    if cfg!(test) {
        return VecDeque::new();
    }
    let Some(path) = art_history_path() else {
        return VecDeque::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return VecDeque::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return VecDeque::new();
    };
    let Some(arr) = val.as_array() else {
        return VecDeque::new();
    };
    let mut out = VecDeque::new();
    for item in arr.iter().take(ART_HISTORY_CAP) {
        let Some(title) = item.get("t").and_then(|v| v.as_str()) else {
            continue;
        };
        let art_url = item.get("a").and_then(|v| v.as_str()).map(str::to_owned);
        let page_url = item.get("u").and_then(|v| v.as_str()).map(str::to_owned);
        if !is_placeholder(title) && (art_url.is_some() || page_url.is_some()) {
            out.push_back((title.to_owned(), ArtQuery { art_url, page_url }));
        }
    }
    out
}

fn save_art_history_disk(entries: &VecDeque<(String, ArtQuery)>) {
    if cfg!(test) {
        return;
    }
    let Some(path) = art_history_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let items: Vec<serde_json::Value> = entries
        .iter()
        .map(|(t, q)| {
            serde_json::json!({
                "t": t,
                "a": q.art_url,
                "u": q.page_url,
            })
        })
        .collect();
    if let Ok(json) = serde_json::to_string(&items) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

fn art_history_sig() -> Signal<VecDeque<(String, ArtQuery)>> {
    ART_HISTORY.with(|cell| {
        if let Some(sig) = cell.get() {
            return sig;
        }
        let (sig, _) = create_root(|| signal(load_art_history_disk()));
        cell.set(Some(sig));
        sig
    })
}

/// Records an MPRIS player's title -> artwork query mapping so secondary streams keep cover art.
/// It goes by the name of the tab, which is what a stream is called.
pub(crate) fn remember_player_art(p: &Player) {
    let tab = crate::now_playing::page(p);
    // Under the name of the site alone, every song would get the cover of the last one.
    if is_placeholder(&tab) {
        return;
    }
    let key = normalize_media_title(&tab);
    let Some(query) = art_query_for(p) else {
        return;
    };
    let sig = art_history_sig();
    let unchanged =
        sig.with_untracked(|list| list.front().is_some_and(|(k, q)| k == &key && q == &query));
    if unchanged {
        return;
    }
    let mut next = sig.get_untracked();
    next.retain(|(k, _)| k != &key);
    next.push_front((key, query));
    next.truncate(ART_HISTORY_CAP);
    save_art_history_disk(&next);
    sig.set(next);
}

/// Looks up the most recently seen MPRIS `ArtQuery` for a media title (reactive to new captures).
pub(crate) fn art_query_for_title(title: &str) -> Option<ArtQuery> {
    if is_placeholder(title) {
        return None;
    }
    let key = normalize_media_title(title);
    art_history_sig().with(|list| list.iter().find(|(k, _)| k == &key).map(|(_, q)| q.clone()))
}

/// Extracts a YouTube / YouTube Music video ID from `music.youtube.com`, `youtube.com`,
/// `youtube-nocookie.com`, or `youtu.be` URLs.
pub(crate) fn extract_youtube_video_id(page_url: &str) -> Option<String> {
    let url = Url::parse(page_url).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let candidate = if host == "youtu.be" {
        url.path_segments()?.find(|s| !s.is_empty())?.to_owned()
    } else if host == "youtube.com"
        || host == "youtube-nocookie.com"
        || host.ends_with(".youtube.com")
        || host.ends_with(".youtube-nocookie.com")
    {
        if let Some((_, v)) = url.query_pairs().find(|(k, _)| k == "v") {
            v.into_owned()
        } else {
            let segs: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
            match segs.as_slice() {
                ["shorts" | "embed" | "live" | "v", id, ..] => (*id).to_owned(),
                _ => return None,
            }
        }
    } else {
        return None;
    };
    let valid = (8..=16).contains(&candidate.len())
        && candidate
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    valid.then_some(candidate)
}

fn fetch_http_bytes(url: &str, min_bytes: usize) -> Option<Vec<u8>> {
    let bytes = ART_CLIENT
        .get(url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) shoji-bar-4/0.1",
        )
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(ART_LIMIT)
        .read_to_vec()
        .ok()?;
    (bytes.len() >= min_bytes).then_some(bytes)
}

fn pixel_rgb_unpremul(px: &[u8]) -> [u8; 3] {
    let a = px[3];
    if a == 255 {
        [px[0], px[1], px[2]]
    } else if a == 0 {
        [0, 0, 0]
    } else {
        let inv = 255.0 / a as f32;
        [
            (px[0] as f32 * inv).round().clamp(0.0, 255.0) as u8,
            (px[1] as f32 * inv).round().clamp(0.0, 255.0) as u8,
            (px[2] as f32 * inv).round().clamp(0.0, 255.0) as u8,
        ]
    }
}

fn line_is_matte_bar<F>(len: usize, sample: F) -> bool
where
    F: Fn(usize) -> [u8; 3],
{
    if len == 0 {
        return false;
    }
    let step = (len / 96).max(1);
    let mut lumas = Vec::with_capacity((len / step) + 1);
    let mut rs = Vec::with_capacity((len / step) + 1);
    let mut gs = Vec::with_capacity((len / step) + 1);
    let mut bs = Vec::with_capacity((len / step) + 1);
    let mut luma_sum = 0.0_f32;
    let mut idx = 0;
    while idx < len {
        let [r, g, b] = sample(idx);
        let l = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
        luma_sum += l;
        lumas.push(l);
        rs.push(r);
        gs.push(g);
        bs.push(b);
        idx += step;
    }
    let n = lumas.len();
    if n == 0 {
        return false;
    }
    let mean_luma = luma_sum / n as f32;
    if mean_luma > 26.0 {
        return false;
    }
    lumas.sort_by(|a, b| a.total_cmp(b));
    let p95_luma = lumas[((n - 1) * 95) / 100];
    let min_luma = lumas[0];
    if p95_luma - min_luma > 22.0 {
        return false;
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mr = rs[n / 2] as i32;
    let mg = gs[n / 2] as i32;
    let mb = bs[n / 2] as i32;
    let mut close = 0usize;
    for i in 0..n {
        if (rs[i] as i32 - mr).abs() <= 22
            && (gs[i] as i32 - mg).abs() <= 22
            && (bs[i] as i32 - mb).abs() <= 22
        {
            close += 1;
        }
    }
    close * 100 >= n * 94
}

/// Detects and strips baked uniform dark letterbox/pillarbox bars from a decoded raster image
/// (such as YouTube Music's `16:9` `i.ytimg.com` thumbnails wrapping square album covers).
/// Returns `Some((crop_w, crop_h, straight_rgba))` when bars `>= 4%` are removed.
fn crop_baked_bars_pixels(w: u32, h: u32, premul_rgba: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let wi = w as usize;
    let hi = h as usize;
    if wi < 16 || hi < 16 || premul_rgba.len() != wi * hi * 4 {
        return None;
    }
    let px_at = |x: usize, y: usize| -> [u8; 3] {
        let off = (y * wi + x) * 4;
        pixel_rgb_unpremul(&premul_rgba[off..off + 4])
    };

    let max_v = (hi * 22) / 100;
    let mut y0 = 0usize;
    while y0 < max_v && line_is_matte_bar(wi, |x| px_at(x, y0)) {
        y0 += 1;
    }
    let mut y1 = hi;
    while hi - y1 < max_v && y1 > y0 + 1 && line_is_matte_bar(wi, |x| px_at(x, y1 - 1)) {
        y1 -= 1;
    }
    if y0 > 0 && y0 + 1 < y1 {
        y0 += 1;
    }
    if y1 < hi && y1 > y0 + 1 {
        y1 -= 1;
    }

    let inner_h = y1 - y0;
    let max_h = (wi * 28) / 100;
    let mut x0 = 0usize;
    while x0 < max_h && line_is_matte_bar(inner_h, |dy| px_at(x0, y0 + dy)) {
        x0 += 1;
    }
    let mut x1 = wi;
    while wi - x1 < max_h && x1 > x0 + 1 && line_is_matte_bar(inner_h, |dy| px_at(x1 - 1, y0 + dy))
    {
        x1 -= 1;
    }
    if x0 > 0 && x0 + 1 < x1 {
        x0 += 1;
    }
    if x1 < wi && x1 > x0 + 1 {
        x1 -= 1;
    }

    let crop_w = x1.saturating_sub(x0);
    let crop_h = y1.saturating_sub(y0);
    let shrank_w = crop_w * 100 <= wi * 96;
    let shrank_h = crop_h * 100 <= hi * 96;
    let enough_w = crop_w * 100 >= wi * 45;
    let enough_h = crop_h * 100 >= hi * 45;
    if (!shrank_w && !shrank_h) || !enough_w || !enough_h {
        return None;
    }

    let mut out = Vec::with_capacity(crop_w * crop_h * 4);
    for y in y0..y1 {
        for x in x0..x1 {
            let off = (y * wi + x) * 4;
            let [r, g, b] = pixel_rgb_unpremul(&premul_rgba[off..off + 4]);
            out.extend_from_slice(&[r, g, b, premul_rgba[off + 3]]);
        }
    }
    Some((crop_w as u32, crop_h as u32, out))
}

fn looks_like_svg_bytes(bytes: &[u8]) -> bool {
    let start = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if start.starts_with(&[0x1f, 0x8b]) {
        return true;
    }
    let prefix = String::from_utf8_lossy(&start[..start.len().min(64)]);
    let trimmed = prefix.trim_start();
    trimmed.starts_with("<svg")
        || trimmed.starts_with("<?xml")
        || trimmed.starts_with("<!--")
        || trimmed.starts_with("<!DOCTYPE")
}

/// Decodes fetched raster cover bytes on the worker thread and trims baked black side/top bars
/// so `ObjectFit::Cover` zooms real artwork edge-to-edge across the entire island.
fn trim_baked_bars(source: ImageSource) -> ImageSource {
    match &source {
        ImageSource::Pixels(_) => return source,
        ImageSource::Bytes(bytes) if looks_like_svg_bytes(bytes) => return source,
        ImageSource::Static(bytes) if looks_like_svg_bytes(bytes) => return source,
        ImageSource::Path(path) => {
            if let Some(ext) = path.extension().and_then(|e| e.to_str())
                && (ext.eq_ignore_ascii_case("svg") || ext.eq_ignore_ascii_case("svgz"))
            {
                return source;
            }
        }
        _ => {}
    }
    let Ok(bitmap) = anti_webui::core::images::decode_bitmap(source.clone(), (720, 720)) else {
        return source;
    };
    let mut cropped = None;
    let _ = bitmap.with_levels(|level, (w, h), pixels| {
        if level == 0 {
            cropped = crop_baked_bars_pixels(w, h, pixels);
        }
    });
    match cropped {
        Some((w, h, data)) => ImageSource::rgba(w, h, data),
        None => source,
    }
}

/// The video a picture of YouTube's is of: `https://i.ytimg.com/vi/ID/hqdefault.jpg`.
fn video_of_picture(url: &Url) -> Option<String> {
    let ours = url.host_str()?.ends_with(".ytimg.com");
    let mut parts = url.path_segments()?;
    let id = (ours && parts.next()?.starts_with("vi")).then(|| parts.next())??;
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    (id.len() == 11 && id.bytes().all(plain)).then(|| id.to_owned())
}

fn load_youtube_thumb(video_id: &str) -> Option<ImageSource> {
    for variant in ["maxresdefault", "mqdefault", "sddefault", "hqdefault"] {
        let thumb_url = format!("https://i.ytimg.com/vi/{video_id}/{variant}.jpg");
        if let Some(bytes) = fetch_http_bytes(&thumb_url, 1024) {
            return Some(trim_baked_bars(bytes.into()));
        }
    }
    None
}

fn load_art_for(query: &ArtQuery) -> Option<ImageSource> {
    if let Some(raw) = query.art_url.as_deref()
        && let Ok(parsed) = Url::parse(raw)
    {
        // A page names a small version of a video's picture; there are larger ones.
        if let Some(art) = video_of_picture(&parsed).and_then(|id| load_youtube_thumb(&id)) {
            return Some(art);
        }
        let direct = match parsed.scheme() {
            "file" => parsed
                .to_file_path()
                .ok()
                .filter(|p| p.is_file())
                .map(ImageSource::from),
            "http" | "https" => fetch_http_bytes(parsed.as_str(), 1).map(Into::into),
            _ => None,
        };
        if let Some(src) = direct {
            return Some(trim_baked_bars(src));
        }
    }
    if let Some(page) = query.page_url.as_deref()
        && let Some(video_id) = extract_youtube_video_id(page)
    {
        return load_youtube_thumb(&video_id);
    }
    None
}

const ART_CACHE_CAP: usize = 8;

thread_local! {
    /// Recent covers keyed by URL / ArtQuery so bar pill and dropdown share decoded covers
    /// without re-downloading.
    static LAST: RefCell<VecDeque<(String, ImageSource)>> = const { RefCell::new(VecDeque::new()) };
}

fn cached(key: &str) -> Option<ImageSource> {
    LAST.with(|l| {
        l.borrow()
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, source)| source.clone())
    })
}

fn remember(key: String, source: ImageSource) {
    LAST.with(|l| {
        let mut cache = l.borrow_mut();
        cache.retain(|(k, _)| k != &key);
        cache.push_front((key, source));
        cache.truncate(ART_CACHE_CAP);
    });
}

pub(crate) fn artwork_for(query: Memo<Option<ArtQuery>>) -> Signal<Option<ImageSource>> {
    let art = signal(None);
    effect(move || {
        let Some(query) = query.get() else {
            art.set(None);
            return;
        };
        let key = query.cache_key();
        if let Some(source) = cached(&key) {
            art.set(Some(source));
            return;
        }
        art.set(None);
        task(move || load_art_for(&query)).then(move |source| {
            if let Some(source) = &source {
                remember(key, source.clone());
            }
            if art.is_alive() {
                art.set(source);
            }
        });
    });
    art
}

/// What an app calls itself, as one would say it: "Mozilla zen" is Zen.
fn app_name(identity: &str) -> String {
    let name = identity.strip_prefix("Mozilla ").unwrap_or(identity);
    let mut chars = name.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The service that plays it, for what has no cover.
fn service_color(p: Option<&Player>) -> Color {
    let tab = p.map(|p| crate::now_playing::page(p)).unwrap_or_default();
    media_source_hint(&tab)
        .accent
        .unwrap_or(rgb(crate::theme::LIVE_BLUE))
}

/// The clouds of a player, in the colors of the cover of what plays.
pub(crate) fn light(current: Memo<Option<Player>>, among_rows: bool) -> Div {
    let art = artwork_for(memo(move || {
        current.with(|p| p.as_ref().and_then(art_query_for))
    }));
    let playing = memo(move || {
        current.with(|p| {
            p.as_ref()
                .is_some_and(|p| p.status == PlaybackStatus::Playing)
        })
    });
    let colors =
        crate::aura::cover_colors(art, move || current.with(|p| service_color(p.as_ref())));
    crate::aura::clouds(colors, playing, among_rows)
}

/// The player of an island: the cover, what plays, where it is, and the three things one does with
/// it, over clouds of the cover's colors. A click anywhere else goes to the tab or app it plays in.
/// Its clouds are the glass's own (`light`), but for when it is one of several things on it.
/// `muted` is None while it has no sound.
pub(crate) fn player(
    current: Memo<Option<Player>>,
    muted: Memo<Option<bool>>,
    among_rows: bool,
) -> Div {
    let art = artwork_for(memo(move || {
        current.with(|p| p.as_ref().and_then(art_query_for))
    }));
    let playing = memo(move || {
        current.with(|p| {
            p.as_ref()
                .is_some_and(|p| p.status == PlaybackStatus::Playing)
        })
    });
    let focus = move || {
        if let Some(p) = untrack(|| current.get()) {
            crate::browser_bridge::focus_media_player(&p);
            close();
        }
    };
    let what = memo(move || {
        current.with(|p| {
            p.as_ref()
                .map(|p| {
                    let by = p.artists.join(", ");
                    let by = if by.is_empty() {
                        app_name(&p.identity)
                    } else {
                        by
                    };
                    (shown_title(&p.title), by)
                })
                .unwrap_or_default()
        })
    });
    let mut root = div()
        .relative()
        .w_full()
        // Its own stacking context, for the clouds to be behind.
        .z_index(0)
        .cursor(CursorIcon::Pointer)
        .on_click(move |_| focus());
    if among_rows {
        root = root.child(light(current, true).z_index(-1));
    }
    root.child(
        div()
            .flex()
            .flex_col()
            .p(16.0_f32)
            .pb(12.0_f32)
            .gap(8.0_f32)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(14.0_f32)
                    .child(cover(art, 64.0, 13.0))
                    .child(song(what)),
            )
            .child(seek_bar(current, playing))
            .child(controls(current, playing, muted)),
    )
}

/// The cover, or a note where there is none.
pub(crate) fn cover(art: Signal<Option<ImageSource>>, size: f32, radius: f32) -> Div {
    div()
        .size(size)
        .flex_none()
        .relative()
        .rounded(radius)
        .overflow_hidden()
        .dyn_style(|s| s.bg(Color::WHITE.with_alpha(0.10)))
        .child(
            div()
                .absolute()
                .inset(0.0)
                .flex()
                .items_center()
                .justify_center()
                .opacity(0.7_f32)
                .child(crate::brand_icons::NOTE.view((size * 0.45).round())),
        )
        .child(
            for_each(
                move || art.get().into_iter().collect::<Vec<_>>(),
                Clone::clone,
                |src| img(src).absolute().inset(0.0).object_fit(ObjectFit::Cover),
            )
            .enter(|s| s.opacity(0.0_f32))
            .exit(|s| s.opacity(0.0_f32))
            .transition(apple_fluid(420)),
        )
}

/// The title over who it is by. A new song slides in as the old one goes.
fn song(what: Memo<(String, String)>) -> Div {
    div()
        .relative()
        .flex_1()
        .min_w(0.0)
        .h(64.0)
        .overflow_hidden()
        .child(
            for_each(
                move || vec![what.get()],
                Clone::clone,
                |(title, by)| {
                    div()
                        .absolute()
                        .inset(0.0)
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap(1.0_f32)
                        // A long one goes on in a second line.
                        .child(
                            TextStyle::TITLE_SMALL
                                .apply(div().w_full().child(title))
                                .max_h(40.0)
                                .overflow_hidden(),
                        )
                        .child(
                            static_txt(TextStyle::BODY_MEDIUM, by)
                                .overflow_hidden()
                                .opacity(0.74_f32),
                        )
                },
            )
            .enter(|s| s.opacity(0.0_f32).translate_x(28.0_f32))
            .exit(|s| s.opacity(0.0_f32).translate_x(-28.0_f32))
            .transition(apple_fluid(420)),
        )
}

fn controls(
    current: Memo<Option<Player>>,
    playing: Memo<bool>,
    muted: Memo<Option<bool>>,
) -> Div {
    use crate::brand_icons::{MUTED, NEXT, PAUSE, PLAY, PREVIOUS, VOLUME};
    let can =
        move |f: fn(&Player) -> bool| memo(move || current.with(|p| p.as_ref().is_some_and(f)));
    let does = move |f: fn(&Player)| {
        move || {
            if let Some(p) = untrack(|| current.get()) {
                f(&p);
            }
        }
    };
    let back = can(|p| p.can_go_previous);
    let next = can(|p| p.can_go_next);
    let is_muted = move || muted.get() == Some(true);
    // At the end of the row, for the three to stay in the middle.
    let mute = div()
        .absolute()
        .right(-4.0_f32)
        .top(0.0_f32)
        .bottom(0.0_f32)
        .flex()
        .items_center()
        .dyn_style(move |s| {
            if is_muted() {
                s.text_color(rgb(crate::theme::LIVE_FAIL))
            } else {
                s
            }
        })
        .child(bare_button(
            move || if is_muted() { MUTED } else { VOLUME },
            20.0,
            move || muted.get().is_some(),
            does(|p| {
                crate::live_activities::toggle_player_mute(p);
            }),
        ));
    div()
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(26.0_f32)
        .child(bare_button(
            || PREVIOUS,
            24.0,
            move || back.get(),
            does(|p| drop(p.previous())),
        ))
        .child(bare_button(
            move || if playing.get() { PAUSE } else { PLAY },
            30.0,
            || true,
            does(|p| drop(p.play_pause())),
        ))
        .child(bare_button(
            || NEXT,
            24.0,
            move || next.get(),
            does(|p| drop(p.next())),
        ))
        .child(mute)
}

/// Where it is, which can be clicked or dragged, between the time so far and the length.
fn seek_bar(current: Memo<Option<Player>>, playing: Memo<bool>) -> Div {
    let can_seek = memo(move || {
        current.with(|p| {
            p.as_ref()
                .is_some_and(|p| p.can_seek && p.length.is_some_and(|l| !l.is_zero()))
        })
    });
    // Where it is dragged to, and for a moment after it is let go, until the player has gone there.
    let held: Signal<Option<f32>> = signal(None);
    let pending: Rc<Cell<Option<Timeout>>> = Rc::new(Cell::new(None));
    // It goes less than a pixel between two of these.
    let tick = clock_at(4, move || playing.get());
    let played = move || {
        tick.get();
        current.with(|p| match p.as_ref() {
            Some(p) => match p.length {
                Some(len) if !len.is_zero() => {
                    (p.position().as_secs_f32() / len.as_secs_f32()).clamp(0.0, 1.0)
                }
                _ => 0.0,
            },
            None => 0.0,
        })
    };
    let progress = move || held.get().unwrap_or_else(played);
    let length = move || {
        current
            .with(|p| p.as_ref().and_then(|p| p.length))
            .unwrap_or_default()
    };
    let go = move |ratio: f32| {
        held.set(Some(ratio));
        if let Some(p) = untrack(|| current.get())
            && let Some(len) = p.length
        {
            drop(p.set_position(len.mul_f32(ratio)));
        }
        if let Some(t) = pending.take() {
            t.cancel();
        }
        pending.set(Some(set_timeout(Duration::from_millis(700), move || {
            if held.is_alive() {
                held.set(None);
            }
        })));
    };
    let time = |f: Box<dyn Fn() -> String>| {
        txt(TextStyle::LABEL_SMALL, f)
            .flex_none()
            .min_w(28.0)
            .opacity(0.74_f32)
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(10.0_f32)
        .child(time(Box::new(move || clock(length().mul_f32(progress())))))
        .child(
            apple_scrubber(
                progress,
                || rgb(0xffffff),
                move || can_seek.get(),
                move |preview| held.set(preview),
                go,
            )
            .flex_1()
            .min_w(0.0),
        )
        .child(time(Box::new(move || {
            let l = length();
            if l.is_zero() { String::new() } else { clock(l) }
        })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cover at one address, without the YouTube fallback.
    fn load_art(url: &str) -> Option<ImageSource> {
        let url = Url::parse(url).ok()?;
        let source = match url.scheme() {
            "file" => Some(url.to_file_path().ok()?.into()),
            "http" | "https" => fetch_http_bytes(url.as_str(), 1).map(Into::into),
            _ => None,
        }?;
        Some(trim_baked_bars(source))
    }

    fn artwork(url: Memo<Option<String>>) -> Signal<Option<ImageSource>> {
        let art = signal(None);
        effect(move || {
            let Some(url) = url.get() else {
                art.set(None);
                return;
            };
            if let Some(source) = cached(&url) {
                art.set(Some(source));
                return;
            }
            art.set(None);
            // A task belongs to this effect run. Changing the URL or closing the panel
            // disposes its callback, so an older download cannot replace the new cover.
            let asked = url.clone();
            task(move || load_art(&asked)).then(move |source| {
                if let Some(source) = &source {
                    remember(url, source.clone());
                }
                if art.is_alive() {
                    art.set(source);
                }
            });
        });
        art
    }
    use anti_webui::core::{channel, images::decode_bitmap};
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, mpsc};
    use std::thread::{self, JoinHandle};

    const COVER: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="3"><rect width="2" height="3" fill="red"/></svg>"#;

    fn server(response: Vec<u8>) -> (String, mpsc::Receiver<()>, mpsc::Sender<()>, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/cover", listener.local_addr().unwrap());
        let (started, received) = mpsc::channel();
        let (release, ready) = mpsc::channel();
        let worker = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut stream = BufReader::new(stream);
            loop {
                let mut line = String::new();
                assert_ne!(stream.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
            }
            let _ = started.send(());
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
            // The client may close early when rejecting the status or body size.
            let _ = stream.get_mut().write_all(&response);
        });
        (url, received, release, worker)
    }

    fn response() -> Vec<u8> {
        let mut response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: image/svg+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            COVER.len()
        )
        .into_bytes();
        response.extend_from_slice(COVER);
        response
    }

    #[test]
    fn the_video_of_a_small_picture_is_known() {
        let of = |u: &str| video_of_picture(&Url::parse(u).unwrap());
        let small = "https://i.ytimg.com/vi/6g3xwhh99-c/hqdefault.jpg?sqp=-oaymwEWCMACELQBIAQ";
        assert_eq!(of(small).as_deref(), Some("6g3xwhh99-c"));
        assert_eq!(of("https://lh3.googleusercontent.com/abc=w544-h544"), None);
        assert_eq!(of("https://i.ytimg.com/vi/../../x"), None);
    }

    #[test]
    fn apps_are_called_as_one_would_say_it() {
        assert_eq!(app_name("Mozilla zen"), "Zen");
        assert_eq!(app_name("Spotify"), "Spotify");
        assert_eq!(app_name(""), "");
        assert_eq!(shown_title("(1652) A talk - YouTube"), "A talk");
        assert_eq!(shown_title("Song | YouTube Music"), "Song");
        assert_eq!(shown_title("Song"), "Song");
    }

    #[test]
    fn remote_cover_can_be_decoded_after_a_redirect() {
        let (url, _, release, worker) = server(response());
        let redirect = format!(
            "HTTP/1.1 302 Found\r\nLocation: {url}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let (url, _, follow, redirect_worker) = server(redirect.into_bytes());
        release.send(()).unwrap();
        follow.send(()).unwrap();
        let cover = load_art(&url).expect("HTTP artwork must reach the image decoder");
        let bitmap = decode_bitmap(cover, (2, 3)).unwrap();
        assert_eq!((bitmap.width(), bitmap.height()), (2, 3));
        worker.join().unwrap();
        redirect_worker.join().unwrap();
    }

    #[test]
    fn local_cover_urls_decode_escaped_paths() {
        let path = std::path::PathBuf::from("/tmp/album art/封面 #1.png");
        let url = Url::from_file_path(&path).unwrap();
        assert_eq!(load_art(url.as_str()), Some(path.into()));
        assert!(load_art("file://remote-host/cover.png").is_none());
        assert!(load_art("ftp://example.com/cover.png").is_none());
    }

    #[test]
    fn failed_or_oversized_downloads_leave_no_cover() {
        let mut oversized = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            ART_LIMIT + 1
        )
        .into_bytes();
        oversized.resize(oversized.len() + ART_LIMIT as usize + 1, b'x');
        for response in [
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            oversized,
        ] {
            let (url, _, release, worker) = server(response);
            release.send(()).unwrap();
            assert!(load_art(&url).is_none());
            worker.join().unwrap();
        }
    }

    #[test]
    fn a_cover_that_came_is_shown_at_once_the_next_time() {
        let (url, _, release, worker) = server(response());
        let (wake, woken) = mpsc::channel();
        channel::set_thread_waker(Arc::new(move || {
            let _ = wake.send(());
        }));
        let first_url = url.clone();
        let (first, owner) = create_root(|| artwork(memo(move || Some(first_url.clone()))));
        release.send(()).unwrap();
        woken.recv_timeout(Duration::from_secs(5)).unwrap();
        channel::pump();
        let cover = first.get().expect("the download must give a cover");
        owner.dispose();
        worker.join().unwrap();

        // The server has gone: only the cache can give it, and the same source is not decoded
        // again.
        let (again, owner) = create_root(|| artwork(memo(move || Some(url.clone()))));
        assert_eq!(again.get(), Some(cover));
        owner.dispose();
        channel::set_thread_waker(Arc::new(|| {}));
    }

    #[test]
    fn late_download_cannot_replace_a_new_or_missing_cover() {
        for next in [Some("file:///tmp/new-cover.png".to_owned()), None] {
            let (url, started, release, worker) = server(response());
            let (wake, woken) = mpsc::channel();
            channel::set_thread_waker(Arc::new(move || {
                let _ = wake.send(());
            }));
            let ((url, art), owner) = create_root(|| {
                let url = signal(Some(url));
                let art = artwork(memo(move || url.get()));
                (url, art)
            });
            started.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(art.get().is_none(), "the UI must not wait for the download");
            url.set(next.clone());
            let expected = next.as_deref().and_then(load_art);
            if next.is_some() {
                woken.recv_timeout(Duration::from_secs(5)).unwrap();
                channel::pump();
                assert_eq!(art.get(), expected);
            }
            release.send(()).unwrap();
            woken.recv_timeout(Duration::from_secs(5)).unwrap();
            channel::pump();
            assert_eq!(art.get(), expected, "the old response must be ignored");
            worker.join().unwrap();
            owner.dispose();
            channel::set_thread_waker(Arc::new(|| {}));
        }
    }

    #[test]
    fn extracts_youtube_and_youtube_music_video_ids() {
        assert_eq!(
            extract_youtube_video_id(
                "https://music.youtube.com/watch?v=p_hf6YBzhw0&list=RDAMVM83zmIfIiNWc"
            )
            .as_deref(),
            Some("p_hf6YBzhw0")
        );
        assert_eq!(
            extract_youtube_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_youtube_video_id("https://youtu.be/dQw4w9WgXcQ?t=42").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_youtube_video_id("https://www.youtube.com/shorts/abcdefghijk").as_deref(),
            Some("abcdefghijk")
        );
        assert_eq!(
            extract_youtube_video_id("https://open.spotify.com/track/12345678901"),
            None
        );
        assert_eq!(
            extract_youtube_video_id("https://music.youtube.com/explore"),
            None
        );
    }

    #[test]
    fn seek_timeout_after_owner_disposal_does_not_panic() {
        let (held, owner) = create_root(|| {
            let held: Signal<Option<f32>> = signal(Some(0.5));
            held
        });
        assert!(held.is_alive());
        owner.dispose();
        assert!(!held.is_alive());
        if held.is_alive() {
            held.set(None);
        }
    }

    #[test]
    fn cleans_and_normalizes_youtube_titles_and_hints() {
        assert_eq!(
            clean_media_title("(1637) SteamOS Is Free Now… - YouTube"),
            "SteamOS Is Free Now… - YouTube"
        );
        assert_eq!(
            clean_media_title("(Cover) Song | YouTube Music"),
            "(Cover) Song | YouTube Music"
        );
        assert_eq!(
            normalize_media_title("(12) My   Song | YouTube Music"),
            "my song | youtube music"
        );
        let hint = |t| media_source_hint(t).accent;
        assert!(hint("ユーエンミー - You & Me | YouTube Music").is_some());
        assert!(hint("(1637) SteamOS - YouTube").is_some());
        assert_eq!(hint("Local FLAC Track"), None);
    }

    #[test]
    fn crop_baked_bars_trims_pillarbox_and_letterbox_but_keeps_full_bleed() {
        let make = |w: u32, h: u32, fill: &dyn Fn(u32, u32) -> [u8; 4]| {
            let mut px = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                for x in 0..w {
                    px.extend_from_slice(&fill(x, y));
                }
            }
            px
        };

        // 16:9 thumbnail with 35px black side pillarboxes around a colorful 90x90 square.
        let pillar = make(160, 90, &|x, y| {
            if (35..125).contains(&x) {
                [(x * 2) as u8, (y * 2 + 40) as u8, 200, 255]
            } else {
                [4, 4, 5, 255]
            }
        });
        let (cw, ch, _) =
            crop_baked_bars_pixels(160, 90, &pillar).expect("must trim 16:9 side pillarboxes");
        assert!((86..=90).contains(&cw), "unexpected cropped width {cw}");
        assert_eq!(ch, 90);

        // 4:3 thumbnail with both top/bottom letterbox (15px) and side pillarbox (35px) bars.
        let both = make(160, 120, &|x, y| {
            if (35..125).contains(&x) && (15..105).contains(&y) {
                [220, (x + y) as u8, 120, 255]
            } else {
                [2, 2, 2, 255]
            }
        });
        let (cw, ch, _) =
            crop_baked_bars_pixels(160, 120, &both).expect("must trim letterbox + pillarbox");
        assert!((86..=90).contains(&cw), "unexpected cropped width {cw}");
        assert!((86..=90).contains(&ch), "unexpected cropped height {ch}");

        // Full-bleed colorful 16:9 image must NOT be cropped.
        let full = make(160, 90, &|x, y| {
            [(x + 40) as u8, (y * 2 + 60) as u8, 180, 255]
        });
        assert!(crop_baked_bars_pixels(160, 90, &full).is_none());
    }
}
