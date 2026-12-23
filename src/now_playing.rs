//! What plays, with what the page itself says of it.
//!
//! The browser's add-on for this shell takes a page's title, artist and cover for itself, so the
//! browser can only tell the system the name of the tab. With a song started from YouTube Music's
//! first page that is just "YouTube Music". `browser_bridge` passes on what the add-on took, and
//! here it is put back in its place. Everything that shows or compares players takes them from
//! `players`, not from the shell's own list.

use crate::media_panel::{clean_media_title, extract_youtube_video_id, normalize_media_title};
use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use std::cell::Cell;
use std::collections::VecDeque;
use url::Url;

/// How many songs back are kept. The page and the browser don't change at the same time, so for a
/// moment the browser still names the song before.
const KEPT: usize = 8;

/// What a page says it plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art_url: Option<String>,
    /// The name of its tab, and where it is.
    pub page_title: String,
    pub url: String,
}

/// The songs of late, the newest first, and whether that one is still there.
#[derive(Clone, Debug, Default, PartialEq)]
struct Songs {
    list: VecDeque<Song>,
    open: bool,
}

impl Songs {
    fn hear(&mut self, song: Option<Song>) {
        let song = song.filter(|s| !s.title.is_empty());
        self.open = song.is_some();
        let Some(song) = song else {
            return;
        };
        self.list.retain(|s| s.title != song.title);
        self.list.push_front(song);
        self.list.truncate(KEPT);
    }

    /// What this player of the browser plays.
    fn of(&self, p: &Player) -> Option<&Song> {
        if !p.name.to_lowercase().contains("firefox") {
            return None;
        }
        self.find(&p.title, p.url.as_deref().unwrap_or(""))
    }

    fn find(&self, title: &str, url: &str) -> Option<&Song> {
        if !is_placeholder(title) {
            let title = normalize_media_title(title);
            let named = self.list.iter().find(|s| {
                title == normalize_media_title(&s.page_title)
                    || title == normalize_media_title(&s.title)
            });
            if named.is_some() {
                return named;
            }
        }
        // From here on only the page that played last can be meant.
        let last = self.list.front().filter(|_| self.open)?;
        let video = extract_youtube_video_id(url);
        let same_video = video.is_some() && video == extract_youtube_video_id(&last.url);
        let same_site = site(url).is_some() && site(url) == site(&last.url);
        (same_video || (is_placeholder(title) && same_site)).then_some(last)
    }
}

thread_local! {
    static SONGS: Cell<Option<Signal<Songs>>> = const { Cell::new(None) };
}

fn songs() -> Signal<Songs> {
    SONGS.with(|s| {
        s.get().unwrap_or_else(|| {
            let (sig, _) = create_root(|| signal(Songs::default()));
            s.set(Some(sig));
            sig
        })
    })
}

/// Takes a `browser-media <json>` line of `browser_bridge`.
pub fn receive(raw: &str) -> Result<(), String> {
    let v: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid json: {e}"))?;
    let song = parse(&v);
    songs().update(|s| s.hear(song));
    Ok(())
}

fn parse(v: &serde_json::Value) -> Option<Song> {
    let text = |k: &str| {
        v.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    v.is_object().then(|| Song {
        title: text("title"),
        artist: text("artist"),
        album: text("album"),
        art_url: Some(text("art_url")).filter(|u| u.starts_with("https://")),
        page_title: text("page_title"),
        url: text("url"),
    })
}

/// Whether it is only the name of a site or browser, so says nothing about what plays.
pub fn is_placeholder(title: &str) -> bool {
    matches!(
        clean_media_title(title).to_lowercase().as_str(),
        "" | "youtube music" | "youtube" | "spotify" | "zen" | "zen browser" | "mozilla zen"
    )
}

fn site(url: &str) -> Option<String> {
    Some(Url::parse(url).ok()?.host_str()?.to_lowercase())
}

/// The title and the rest as the page says them.
fn complete(mut p: Player, s: Option<&Song>) -> Player {
    let Some(s) = s else {
        return p;
    };
    p.title = s.title.clone();
    if !s.artist.is_empty() {
        p.artists = vec![s.artist.clone()];
    }
    if !s.album.is_empty() {
        p.album = s.album.clone();
    }
    if s.art_url.is_some() {
        p.art_url = s.art_url.clone();
    }
    p
}

/// All players, with what their pages say of them.
pub fn players() -> Vec<Player> {
    let all = media().players();
    songs().with(|s| {
        all.into_iter()
            .map(|p| {
                let song = s.of(&p);
                complete(p, song)
            })
            .collect()
    })
}

pub fn player(name: &str) -> Option<Player> {
    players().into_iter().find(|p| p.name == name)
}

/// The tab a player is in: its name, which is also what its sound stream is called, and where it is.
/// `p` is from `players`.
pub fn page(p: &Player) -> (String, Option<String>) {
    songs()
        .with(|s| {
            let s = s.of(p)?;
            let title = Some(s.page_title.clone()).filter(|t| !t.is_empty())?;
            Some((title, Some(s.url.clone()).filter(|u| !u.is_empty())))
        })
        .unwrap_or_else(|| (p.title.clone(), p.url.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, page_title: &str, url: &str) -> Song {
        let v = serde_json::json!({
            "title": title, "artist": "Someone", "page_title": page_title, "url": url,
            "art_url": "https://lh3.googleusercontent.com/a",
        });
        parse(&v).unwrap()
    }

    /// What Zen said with a song started from YouTube Music's first page, on 23 December 2026.
    #[test]
    fn a_song_from_the_first_page_gets_its_name() {
        let mut s = Songs::default();
        let home = "https://music.youtube.com/";
        assert_eq!(s.find("YouTube Music", home), None);
        s.hear(Some(song("Song A", "YouTube Music", home)));
        assert_eq!(s.find("YouTube Music", home).unwrap().title, "Song A");
        // Another site's tab without a name is not it, and neither is anything once it is closed.
        assert_eq!(s.find("YouTube", "https://www.youtube.com/"), None);
        s.hear(None);
        assert_eq!(s.find("YouTube Music", home), None);
    }

    #[test]
    fn the_song_before_keeps_its_details_until_the_browser_follows() {
        let mut s = Songs::default();
        let at = |v: &str| format!("https://music.youtube.com/watch?v={v}");
        s.hear(Some(song(
            "Song A",
            "Song A | YouTube Music",
            &at("aaaaaaaaaaa"),
        )));
        s.hear(Some(song(
            "Song B",
            "Song B | YouTube Music",
            &at("bbbbbbbbbbb"),
        )));
        let found = |t: &str, u: &str| s.find(t, u).map(|s| s.title.clone());
        assert_eq!(
            found("Song A | YouTube Music", &at("aaaaaaaaaaa")).as_deref(),
            Some("Song A")
        );
        assert_eq!(
            found("(3) Song B | YouTube Music", "").as_deref(),
            Some("Song B")
        );
        assert_eq!(
            found("YouTube Music", &at("bbbbbbbbbbb")).as_deref(),
            Some("Song B")
        );
        // A video in another tab stays what it is.
        assert_eq!(
            found(
                "Some Video - YouTube",
                "https://www.youtube.com/watch?v=ccccccccccc"
            ),
            None
        );
    }

    #[test]
    fn songs_are_not_kept_forever() {
        let mut s = Songs::default();
        for i in 0..30 {
            s.hear(Some(song(&format!("Song {i}"), "", "")));
        }
        s.hear(Some(song("Song 29", "New name", "")));
        assert_eq!(s.list.len(), KEPT);
        assert_eq!(s.list[0].page_title, "New name");
    }
}
