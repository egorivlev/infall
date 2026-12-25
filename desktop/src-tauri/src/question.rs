//! What the answer to a question of the app's means. The app asks in messages of the system's,
//! each with a button that goes on with something and one that does not; what the systems say
//! about which was pressed differs. Here and nowhere else it becomes "go on" or "do not".

use rfd::MessageDialogResult;

/// The answer to a question asked through rfd, whose button to go on says `go`. macOS gives the
/// words of the button. Linux and Windows give "OK" for the first of two and "Cancel" for the
/// second, which is what Esc and closing the question give as well: there the button that goes
/// on has to be the first.
#[cfg_attr(not(any(target_os = "macos", infall_updater)), allow(dead_code))]
pub fn goes(go: &str, said: &MessageDialogResult) -> bool {
    match said {
        MessageDialogResult::Custom(words) => words == go,
        MessageDialogResult::Ok | MessageDialogResult::Yes => true,
        MessageDialogResult::Cancel | MessageDialogResult::No => false,
    }
}

/// Whether a person answered at all, on macOS: there a button gives its words, and anything else
/// means that AppKit closed the question. It does that with one that does not hold up a log-out
/// (`quitting::question_lets_end`), whenever something asks the app to quit.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn was_answered(said: &MessageDialogResult) -> bool {
    matches!(said, MessageDialogResult::Custom(_))
}

/// The answer of a dialog of the app's own on Linux (`quitting::asks`): only the button that
/// goes on gives `Accept`.
#[cfg(target_os = "linux")]
pub fn goes_on_gtk(said: gtk::ResponseType) -> bool {
    said == gtk::ResponseType::Accept
}

/// The answer of a Windows message box with "OK" and "Cancel" (`quitting::asks`): "OK" goes on,
/// and 0 does, when it could not be shown.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn goes_on_windows(said: i32) -> bool {
    matches!(said, 0 | 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use MessageDialogResult::{Cancel, Custom, No, Ok, Yes};

    #[derive(Debug, Clone, Copy)]
    enum System {
        MacOs,
        Linux,
        Windows,
    }
    use System::*;

    /// What a person can do with a question of two buttons.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Does {
        First,
        Second,
        /// Esc, or closing it.
        Dismisses,
    }
    use Does::*;

    /// What rfd 0.17 says then, for `OkCancelCustom(first, second)`: read in its source, in
    /// `backend/{macos,gtk3,win_cid}/message_dialog.rs`.
    fn rfd(system: System, first: &str, second: &str, does: Does) -> MessageDialogResult {
        match (system, does) {
            (MacOs, First) => Custom(first.to_owned()),
            (MacOs, Second) => Custom(second.to_owned()),
            // Never the words on them, and the second is not to be told from Esc.
            (Linux | Windows, First) => Ok,
            (Linux | Windows, Second) | (_, Dismisses) => Cancel,
        }
    }

    #[test]
    fn every_answer_rfd_can_give_is_one_or_the_other() {
        for (said, on) in [
            (Ok, true),
            (Yes, true),
            (No, false),
            (Cancel, false),
            (Custom("Go".to_owned()), true),
            (Custom("Stay".to_owned()), false),
            (Custom(String::new()), false),
        ] {
            assert_eq!(goes("Go", &said), on, "{said:?}");
        }
    }

    #[test]
    fn with_the_button_that_goes_on_first_only_that_one_goes_on() {
        for system in [MacOs, Linux, Windows] {
            for does in [First, Second, Dismisses] {
                let said = rfd(system, "Go", "Stay", does);
                assert_eq!(goes("Go", &said), does == First, "{system:?} {does:?}");
            }
        }
    }

    #[test]
    fn on_macos_only_a_button_answers() {
        for does in [First, Second] {
            assert!(was_answered(&rfd(MacOs, "Stay", "Go", does)));
        }
        // Closed by AppKit itself, when something asks the app to quit.
        assert!(!was_answered(&rfd(MacOs, "Stay", "Go", Dismisses)));
    }

    /// The safe button first, where Return presses it: only on macOS can the other one be told
    /// from Esc then. Elsewhere such a question is not rfd's to ask (`shell::goes_on`).
    #[test]
    fn with_the_safe_button_first_only_macos_says_which_it_was() {
        for does in [First, Second, Dismisses] {
            let said = rfd(MacOs, "Stay", "Go", does);
            assert_eq!(goes("Go", &said), does == Second, "{does:?}");
        }
        for system in [Linux, Windows] {
            let (go, esc) = (Second, Dismisses);
            assert_eq!(
                rfd(system, "Stay", "Go", go),
                rfd(system, "Stay", "Go", esc)
            );
        }
    }

    #[test]
    fn a_windows_message_box_goes_on_with_ok_and_when_it_cannot_be_shown() {
        // IDOK, IDCANCEL (Esc and closing it too), and 0: nobody could be asked, and the app
        // has to close.
        for (said, on) in [(1, true), (2, false), (0, true), (6, false), (7, false)] {
            assert_eq!(goes_on_windows(said), on, "{said}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_dialog_of_our_own_on_linux_has_one_answer_that_goes_on() {
        use gtk::ResponseType::*;
        for (said, on) in [
            (Accept, true),
            (Reject, false),
            (Cancel, false),
            // Closing it, and Esc.
            (DeleteEvent, false),
            (None, false),
            (Close, false),
            (Ok, false),
            (Yes, false),
            (No, false),
            (Apply, false),
            (Help, false),
            (Other(7), false),
        ] {
            assert_eq!(goes_on_gtk(said), on, "{said:?}");
        }
    }
}
