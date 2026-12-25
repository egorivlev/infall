//! Leaving a Workspace with something typed in it (docs/specs/desktop.md, "Leaving with
//! something typed"): the page is asked to finish what leaving saves, and the person when words
//! would be lost. No Tauri types; `shell` closes, quits and switches by it.
//!
//! The page has to be asked: a web view that is closed is let go without any of the events a
//! browser gives a page before it goes.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long the page may take to answer. It gives itself about four seconds, by a timer that
/// the system may slow down while its window is hidden.
pub const ANSWER: Duration = Duration::from_secs(5);
/// How long the old page may take to go, once it is left.
pub const GONE: Duration = Duration::from_secs(1);

/// What has the Workspace left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Its window is closed.
    Window,
    /// The app quits.
    Quit,
    /// "Switch Workspace…".
    Switch,
    /// "Restart to update": only in a build with the updater.
    #[cfg_attr(not(infall_updater), allow(dead_code))]
    Update,
}

/// Why the person is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsaved {
    /// The page says that words would be lost.
    Lost,
    /// It does not answer.
    NotKnown,
}

/// The question, in a message of the system's.
#[derive(Debug, PartialEq, Eq)]
pub struct Question {
    pub title: String,
    pub text: String,
    /// The safe answer.
    pub stay: &'static str,
    pub go: String,
}

impl Question {
    /// The text where the buttons can only be "OK" and "Cancel".
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn ok_or_cancel(&self) -> String {
        let (stay, go) = (self.stay.to_lowercase(), self.go.to_lowercase());
        format!("{}\n\nChoose Cancel to {stay}, or OK to {go}.", self.text)
    }
}

pub fn question(way: Way, unsaved: Unsaved) -> Question {
    let does = match way {
        Way::Window => "Close",
        Way::Quit => "Quit",
        Way::Switch | Way::Update => "Leave",
    };
    let why = match unsaved {
        Unsaved::Lost => {
            "Something you typed in this workspace could not be saved. It is lost if you go on."
        }
        Unsaved::NotKnown => {
            "This workspace does not answer, so what you typed last may not be saved. It may be \
             lost if you go on."
        }
    };
    let update = match way {
        Way::Update => " If you stay, the update is not installed now.",
        _ => "",
    };
    Question {
        title: format!("{does} without saving what you typed?"),
        text: format!("{why}{update}"),
        stay: "Stay",
        go: format!("{does} without saving"),
    }
}

/// What the app runs in the main window to ask its page. The bridge script (bridge.js) hears
/// it, asks the page, and answers with the number.
pub fn page_script(ticket: u64) -> String {
    format!("window.dispatchEvent(new CustomEvent('infall-leaving', {{ detail: {ticket} }}))")
}

/// What the app runs there once the Workspace is left: the page must not ask by itself whether
/// it may go. One from before it could be told, or none, does nothing.
pub const GO_SCRIPT: &str = "try { window.__infallUnsent.go(); } catch (e) {}";

/// The one attempt to leave there can be at a time.
#[derive(Default, Clone)]
pub struct Leaving(Arc<(Mutex<Now>, Condvar)>);

#[derive(Default)]
struct Now {
    /// The number of the last attempt.
    ticket: u64,
    /// Whether it is on.
    on: bool,
    /// What the page answered to it: whether words would be lost; `None` inside for a page that
    /// cannot say.
    said: Option<Option<bool>>,
    /// The person is being asked.
    asking: bool,
    /// Something asked to leave once more while the person was being asked.
    wanted: bool,
    /// The page is gone.
    gone: bool,
    /// The page of the main window has loaded: before that nothing can be typed in it.
    loaded: bool,
}

/// An attempt to leave. Another one cannot begin before this is dropped.
pub struct Attempt {
    leaving: Leaving,
    ticket: u64,
}

impl Drop for Attempt {
    fn drop(&mut self) {
        let mut now = self.leaving.now();
        // Not another one that has begun since.
        if now.ticket == self.ticket {
            now.on = false;
        }
    }
}

impl Leaving {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.0.lock().unwrap()
    }

    /// Begins an attempt; `None` while another one is on, which decides.
    pub fn begin(&self) -> Option<Attempt> {
        let mut now = self.now();
        if now.on {
            now.wanted = now.asking;
            return None;
        }
        *now = Now {
            ticket: now.ticket + 1,
            on: true,
            loaded: now.loaded,
            ..Now::default()
        };
        Some(Attempt {
            leaving: self.clone(),
            ticket: now.ticket,
        })
    }

    /// The page's answer to the attempt `ticket`: whether words would be lost, `None` when the
    /// page is from before it could say. Counts once, and only for the attempt that is on.
    pub fn said(&self, ticket: u64, lost: Option<bool>) {
        let mut now = self.now();
        if now.on && now.ticket == ticket && now.said.is_none() {
            now.said = Some(lost);
            self.0.1.notify_all();
        }
    }

    /// A main window opens: its page has not loaded yet.
    pub fn opens(&self) {
        self.now().loaded = false;
    }

    /// The page of the main window has loaded, for the first time or again.
    pub fn loaded(&self) {
        self.now().loaded = true;
    }

    /// Whether an attempt is on.
    pub fn is_on(&self) -> bool {
        self.now().on
    }

    /// Whether the person is being asked right now.
    pub fn is_asking(&self) -> bool {
        self.now().asking
    }

    /// The page of the main window has made way for an empty one.
    pub fn gone(&self) {
        self.now().gone = true;
        self.0.1.notify_all();
    }

    /// Waits until `done`, at most `limit`; whether it came to that.
    fn wait(&self, limit: Duration, done: impl Fn(&Now) -> bool) -> (MutexGuard<'_, Now>, bool) {
        let until = Instant::now() + limit;
        let mut now = self.now();
        while !done(&now) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return (now, false);
            }
            now = self.0.1.wait_timeout(now, left).unwrap().0;
        }
        (now, true)
    }
}

impl Attempt {
    /// Whether to go on. `ask` puts the question to the page, with this attempt's number, and
    /// says whether there was a page to ask; the page has `limit` to answer. When words would be
    /// lost, or it does not answer, `person` decides. A page that has not loaded yet is not
    /// asked. Blocking.
    ///
    /// `person` gives `None` when the question was closed without an answer, which macOS does
    /// with it when something asks the app to quit. An answer is the last word: there is never
    /// more than one question for each request to leave.
    pub fn may_leave(
        &self,
        limit: Duration,
        ask: impl FnOnce(u64) -> bool,
        mut person: impl FnMut(Unsaved) -> Option<bool>,
    ) -> bool {
        let loaded = self.leaving.now().loaded;
        if !loaded || !ask(self.ticket) {
            return true;
        }
        let mut person = |unsaved| {
            self.leaving.now().asking = true;
            loop {
                let answer = person(unsaved);
                let mut now = self.leaving.now();
                // Closed without an answer: again only when somebody asked to leave meanwhile,
                // and once for that. Otherwise that was staying, and the attempt ends here, so
                // that a request from now on is one of its own.
                if answer.is_none() && std::mem::take(&mut now.wanted) {
                    continue;
                }
                now.asking = false;
                now.on = answer.is_some();
                return answer.unwrap_or(false);
            }
        };
        let said = self.leaving.wait(limit, |now| now.said.is_some()).0.said;
        match said {
            // Nothing typed is lost, or the page cannot say: as before it could.
            Some(Some(false) | None) => true,
            Some(Some(true)) => person(Unsaved::Lost),
            None => person(Unsaved::NotKnown),
        }
    }

    /// Waits until the old page is gone ([`Leaving::gone`]), at most `limit`.
    pub fn until_gone(&self, limit: Duration) -> bool {
        self.leaving.wait(limit, |now| now.gone).1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Instant;

    const LONG: Duration = Duration::from_secs(20);

    /// A person who is not asked.
    fn nobody(unsaved: Unsaved) -> Option<bool> {
        panic!("nobody is asked: {unsaved:?}")
    }

    /// With a page that has loaded.
    fn open() -> Leaving {
        let leaving = Leaving::default();
        leaving.opens();
        leaving.loaded();
        leaving
    }

    /// One attempt against a page that answers `lost` at once.
    fn against(
        leaving: &Leaving,
        lost: Option<bool>,
        person: impl FnMut(Unsaved) -> Option<bool>,
    ) -> bool {
        let attempt = leaving.begin().unwrap();
        let page = |ticket| {
            leaving.said(ticket, lost);
            true
        };
        attempt.may_leave(LONG, page, person)
    }

    #[test]
    fn a_page_with_nothing_unsaved_is_left_without_a_question() {
        let leaving = open();
        let started = Instant::now();
        assert!(against(&leaving, Some(false), nobody));
        // An older page knows of nothing unsaved: as before.
        assert!(against(&leaving, None, nobody));
        // No page there to ask.
        let attempt = leaving.begin().unwrap();
        assert!(attempt.may_leave(LONG, |_| false, nobody));
        assert!(started.elapsed() < Duration::from_secs(5), "nor waited for");
    }

    #[test]
    fn when_words_would_be_lost_the_person_decides() {
        let leaving = open();
        for leaves in [true, false, true] {
            let mut asked = 0;
            let left = against(&leaving, Some(true), |unsaved| {
                asked += 1;
                assert_eq!(unsaved, Unsaved::Lost);
                Some(leaves)
            });
            assert_eq!((left, asked), (leaves, 1));
        }
    }

    #[test]
    fn a_page_that_does_not_answer_is_waited_for_only_so_long() {
        const LIMIT: Duration = Duration::from_millis(200);
        let leaving = open();
        for leaves in [false, true] {
            let attempt = leaving.begin().unwrap();
            let started = Instant::now();
            let left = attempt.may_leave(
                LIMIT,
                |_| true,
                |unsaved| {
                    assert_eq!(unsaved, Unsaved::NotKnown);
                    assert!(started.elapsed() >= LIMIT);
                    Some(leaves)
                },
            );
            assert_eq!(left, leaves);
            assert!(started.elapsed() < Duration::from_secs(5));
        }
    }

    #[test]
    fn an_answer_that_takes_a_moment_is_the_answer() {
        let leaving = open();
        for lost in [false, true] {
            let attempt = leaving.begin().unwrap();
            let page = leaving.clone();
            let ask = move |ticket| {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(50));
                    page.said(ticket, Some(lost));
                });
                true
            };
            let person = |unsaved| {
                assert_eq!((unsaved, lost), (Unsaved::Lost, true));
                Some(false)
            };
            assert_eq!(attempt.may_leave(LONG, ask, person), !lost);
        }
    }

    #[test]
    fn an_answer_counts_for_the_attempt_it_was_asked_in_and_once() {
        const LIMIT: Duration = Duration::from_millis(100);
        let leaving = open();
        // Too late for the first one; the person stayed.
        let attempt = leaving.begin().unwrap();
        let mut first = 0;
        assert!(!attempt.may_leave(
            LIMIT,
            |ticket| {
                first = ticket;
                true
            },
            |_| Some(false)
        ));
        drop(attempt);
        leaving.said(first, Some(false));
        // Nor does a page that makes numbers up get a word in, nor one that changes its mind.
        let attempt = leaving.begin().unwrap();
        let page = |ticket| {
            assert_ne!(ticket, first);
            for other in [first, ticket + 1, 0, u64::MAX] {
                leaving.said(other, Some(false));
            }
            leaving.said(ticket, Some(true));
            leaving.said(ticket, Some(false));
            true
        };
        let mut asked = false;
        assert!(!attempt.may_leave(LONG, page, |_| {
            asked = true;
            Some(false)
        }));
        assert!(asked);
        drop(attempt);
        // With no attempt on, an answer is nothing.
        leaving.said(first + 1, Some(false));
        let attempt = leaving.begin().unwrap();
        assert!(!attempt.may_leave(LIMIT, |_| true, |_| Some(false)));
    }

    #[test]
    fn a_second_press_neither_stacks_nor_skips_the_question() {
        let leaving = open();
        let (shown, question) = mpsc::channel();
        let (answer, person) = mpsc::channel::<bool>();
        std::thread::scope(|scope| {
            let on = leaving.clone();
            let first = scope.spawn(move || {
                let attempt = on.begin().unwrap();
                let page = |ticket| {
                    on.said(ticket, Some(true));
                    true
                };
                let left = attempt.may_leave(LONG, page, |_| {
                    shown.send(()).unwrap();
                    Some(person.recv().unwrap())
                });
                (left, attempt)
            });
            question.recv().unwrap();
            for _ in 0..3 {
                assert!(leaving.begin().is_none());
                // It is brought to the front instead.
                assert!(leaving.is_asking());
            }
            answer.send(true).unwrap();
            let (left, attempt) = first.join().unwrap();
            assert!(left);
            assert!(!leaving.is_asking());
            // Nor while the window is being closed.
            assert!(leaving.begin().is_none());
            drop(attempt);
            assert!(leaving.begin().is_some());
        });
    }

    /// Asks the person over and over, as long as it is asked to, and counts.
    fn questions(
        leaving: &Leaving,
        mut person: impl FnMut(usize) -> Option<bool>,
    ) -> (bool, usize) {
        let mut asked = 0;
        let left = against(leaving, Some(true), |_| {
            asked += 1;
            assert!(asked < 50, "it asks for ever");
            person(asked)
        });
        (left, asked)
    }

    #[test]
    fn once_there_is_an_answer_nothing_asks_again() {
        for leaves in [true, false] {
            for presses in 0..4 {
                let leaving = open();
                let answered = questions(&leaving, |_| {
                    // Pressed again while the question is open.
                    for _ in 0..presses {
                        assert!(leaving.begin().is_none());
                    }
                    Some(leaves)
                });
                assert_eq!(answered, (leaves, 1), "{presses} more presses");
            }
        }
    }

    #[test]
    fn while_the_workspace_is_being_left_nothing_asks() {
        let leaving = open();
        let attempt = leaving.begin().unwrap();
        let page = |ticket| {
            leaving.said(ticket, Some(true));
            true
        };
        assert!(attempt.may_leave(LONG, page, |_| Some(true)));
        // The window closes, quitting is asked for once more, by the system too.
        for _ in 0..5 {
            assert!(leaving.begin().is_none());
            assert!(!leaving.is_asking());
        }
    }

    #[test]
    fn a_question_the_system_closes_is_asked_again_only_for_another_request() {
        // Closed, and nobody wants to leave any more: that is staying. It does not come back.
        let leaving = open();
        assert_eq!(questions(&leaving, |_| None), (false, 1));
        // What closed it was another request to quit: that one gets its question. One each,
        // however often.
        for requests in 1..4 {
            let answered = questions(&leaving, |asked| {
                if asked <= requests {
                    assert!(leaving.begin().is_none());
                }
                None
            });
            assert_eq!(answered, (false, requests + 1));
        }
        // And the answer to it is the last word.
        let answered = questions(&leaving, |asked| match asked {
            1 => {
                assert!(leaving.begin().is_none());
                None
            }
            _ => Some(true),
        });
        assert_eq!(answered, (true, 2));
    }

    #[test]
    fn a_request_that_comes_just_after_the_question_was_closed_is_not_lost() {
        let leaving = open();
        let attempt = leaving.begin().unwrap();
        let page = |ticket| {
            leaving.said(ticket, Some(true));
            true
        };
        assert!(!attempt.may_leave(LONG, page, |_| None));
        // The first attempt is over, though what made it has not gone yet, and does not end the
        // next one when it goes.
        let next = leaving.begin().expect("a question of its own");
        drop(attempt);
        assert!(leaving.is_on());
        drop(next);
        assert!(!leaving.is_on());
    }

    #[test]
    fn the_old_page_is_waited_for_until_it_is_gone_but_not_for_ever() {
        let leaving = open();
        let attempt = leaving.begin().unwrap();
        let started = Instant::now();
        assert!(!attempt.until_gone(Duration::from_millis(100)));
        assert!(started.elapsed() >= Duration::from_millis(100));
        let page = leaving.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            page.gone();
        });
        assert!(attempt.until_gone(LONG));
        drop(attempt);
        // Said of the page before: the next one is still there.
        leaving.gone();
        let attempt = leaving.begin().unwrap();
        assert!(!attempt.until_gone(Duration::from_millis(50)));
    }

    #[test]
    fn a_page_that_has_not_loaded_yet_has_nothing_typed() {
        let leaving = Leaving::default();
        let asks = |_| panic!("the page is asked");
        leaving.opens();
        for _ in 0..2 {
            let attempt = leaving.begin().unwrap();
            assert!(attempt.may_leave(LONG, asks, nobody));
        }
        // Loaded, it is asked, however many attempts there were.
        leaving.loaded();
        for _ in 0..2 {
            assert!(!against(&leaving, Some(true), |_| Some(false)));
        }
        // The next Workspace's page is another one.
        leaving.opens();
        assert!(leaving.begin().unwrap().may_leave(LONG, asks, nobody));
    }

    #[test]
    fn the_question_names_what_was_asked_for_and_the_safe_answer() {
        for way in [Way::Window, Way::Quit, Way::Switch, Way::Update] {
            for unsaved in [Unsaved::Lost, Unsaved::NotKnown] {
                let question = question(way, unsaved);
                assert!(question.title.ends_with('?'), "{}", question.title);
                assert!(question.text.ends_with('.'), "{}", question.text);
                assert_eq!(question.stay, "Stay");
                assert_ne!(question.go, question.stay);
                let does = match way {
                    Way::Window => "Close",
                    Way::Quit => "Quit",
                    Way::Switch | Way::Update => "Leave",
                };
                assert_eq!(question.go, format!("{does} without saving"));
            }
        }
        let asked = question(Way::Switch, Unsaved::Lost);
        assert_eq!(asked.title, "Leave without saving what you typed?");
        assert_eq!(asked.go, "Leave without saving");
        let plain = asked.ok_or_cancel();
        assert!(plain.ends_with("Choose Cancel to stay, or OK to leave without saving."));
        assert!(question(Way::Update, Unsaved::Lost).text.contains("update"));
    }

    #[test]
    fn the_page_is_asked_with_a_number_and_nothing_else() {
        assert_eq!(
            page_script(7),
            "window.dispatchEvent(new CustomEvent('infall-leaving', { detail: 7 }))"
        );
        // And told that it may go, if it knows about that.
        assert_eq!(
            GO_SCRIPT,
            "try { window.__infallUnsent.go(); } catch (e) {}"
        );
    }
}
