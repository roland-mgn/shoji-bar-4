//! Several things behind one pill, as cards of a stack: which one is in front, and who puts it
//! there. A middle click goes on to the next. One that asks, fails or finishes comes to the front
//! by itself, and otherwise the one that was chosen stays.

use anti_webui::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long after a middle click a pill doesn't open to say what is in front now.
const QUIET: Duration = Duration::from_millis(400);

/// What brings a card to the front, the more important the later here.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum News {
    Finished,
    Failed,
    /// Waits for this to be answered.
    Asks(String),
}

/// One card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub news: Option<News>,
}

/// A pill and what is in it, always in the same order.
pub type Stack = (String, Vec<Entry>);

struct Shared {
    front: Signal<HashMap<String, String>>,
    known: RefCell<HashMap<(String, String), News>>,
    turned: RefCell<HashMap<String, Instant>>,
}

fn shared() -> &'static Shared {
    thread_local! {
        static SHARED: Cell<Option<&'static Shared>> = const { Cell::new(None) };
    }
    SHARED.with(|cell| {
        cell.get().unwrap_or_else(|| {
            let (s, _) = create_root(|| {
                &*Box::leak(Box::new(Shared {
                    front: signal(HashMap::new()),
                    known: RefCell::default(),
                    turned: RefCell::default(),
                }))
            });
            cell.set(Some(s));
            s
        })
    })
}

/// The card that was put in front, by a click or by its news. It may be gone by now.
pub fn chosen(pill: &str) -> Option<String> {
    shared().front.with(|f| f.get(pill).cloned())
}

/// Puts the card after `now` in front, starting over at the end.
pub fn turn(pill: &str, entries: &[Entry], now: &str) {
    let Some(next) = after(entries, now) else {
        return;
    };
    let s = shared();
    s.turned
        .borrow_mut()
        .insert(pill.to_owned(), Instant::now());
    s.front.update(|f| {
        f.insert(pill.to_owned(), next);
    });
}

/// Whether what is in front of `pill` has just changed because of a click.
pub fn just_turned(pill: &str) -> bool {
    shared()
        .turned
        .borrow()
        .get(pill)
        .is_some_and(|t| t.elapsed() < QUIET)
}

fn after(entries: &[Entry], now: &str) -> Option<String> {
    if entries.len() < 2 {
        return None;
    }
    let at = entries.iter().position(|e| e.id == now).unwrap_or(0);
    Some(entries[(at + 1) % entries.len()].id.clone())
}

/// The card its news brings to the front: the most important of what is `new`, unless the one in
/// front waits for an answer and this doesn't.
fn called(entries: &[Entry], new: &[&Entry], front: Option<&str>) -> Option<String> {
    let best = new.iter().max_by(|a, b| a.news.cmp(&b.news))?;
    let asks = |e: &Entry| matches!(e.news, Some(News::Asks(_)));
    let held = entries
        .iter()
        .any(|e| Some(e.id.as_str()) == front && asks(e));
    (!held || asks(best)).then(|| best.id.clone())
}

/// Follows what `stacks` says for the news in it.
pub fn install(stacks: impl Fn() -> Vec<Stack> + 'static) {
    create_root(move || {
        effect(move || {
            let stacks = stacks();
            untrack(|| follow_news(&stacks));
        });
    });
}

fn follow_news(stacks: &[Stack]) {
    let s = shared();
    let old = s.front.get_untracked();
    let mut front = old.clone();
    let mut known = s.known.borrow_mut();
    known.retain(|(pill, id), _| {
        stacks
            .iter()
            .any(|(p, l)| p == pill && l.iter().any(|e| e.id == *id && e.news.is_some()))
    });
    front.retain(|pill, id| {
        stacks
            .iter()
            .any(|(p, l)| p == pill && l.iter().any(|e| e.id == *id))
    });
    for (pill, entries) in stacks {
        let mut new = Vec::new();
        for e in entries {
            let Some(news) = &e.news else { continue };
            let last = known.insert((pill.clone(), e.id.clone()), news.clone());
            if last.as_ref() != Some(news) {
                new.push(e);
            }
        }
        if let Some(id) = called(entries, &new, front.get(pill).map(String::as_str)) {
            front.insert(pill.clone(), id);
        }
    }
    drop(known);
    if front != old {
        s.front.set(front);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: &str, news: Option<News>) -> Entry {
        Entry {
            id: id.into(),
            news,
        }
    }

    fn asks() -> Option<News> {
        Some(News::Asks("Go on?".into()))
    }

    #[test]
    fn a_click_goes_round() {
        let l = [e("a", None), e("b", None), e("c", None)];
        assert_eq!(after(&l, "a").as_deref(), Some("b"));
        assert_eq!(after(&l, "c").as_deref(), Some("a"));
        assert_eq!(after(&l[..1], "a"), None);
    }

    #[test]
    fn the_most_important_news_comes_to_the_front() {
        let l = [
            e("done", Some(News::Finished)),
            e("lost", Some(News::Failed)),
            e("asks", asks()),
        ];
        let all: Vec<&Entry> = l.iter().collect();
        assert_eq!(called(&l, &all, None).as_deref(), Some("asks"));
        assert_eq!(called(&l, &all[..2], None).as_deref(), Some("lost"));
        assert_eq!(called(&l, &[], Some("done")), None);
        // One that waits for an answer is not put behind by something that is only over.
        assert_eq!(called(&l, &all[..1], Some("asks")), None);
        assert_eq!(called(&l, &all[..1], Some("lost")).as_deref(), Some("done"));
    }

    #[test]
    fn a_choice_stays_until_there_is_news() {
        let stack = |b: Option<News>| vec![("p1".to_owned(), vec![e("a", None), e("b", b)])];
        follow_news(&stack(None));
        assert_eq!(chosen("p1"), None);
        turn("p1", &stack(None)[0].1, "b");
        follow_news(&stack(None));
        assert_eq!(chosen("p1").as_deref(), Some("a"));
        follow_news(&stack(Some(News::Finished)));
        assert_eq!(chosen("p1").as_deref(), Some("b"));
        // The same news a second time is none.
        turn("p1", &stack(None)[0].1, "b");
        follow_news(&stack(Some(News::Finished)));
        assert_eq!(chosen("p1").as_deref(), Some("a"));
        follow_news(&[]);
        assert_eq!(chosen("p1"), None);
    }
}
