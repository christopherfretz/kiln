//! The table of [`decide`], with sets made by hand.

use kiln_ast::DeclId;

use super::Kind::{Member, Via};
use super::{Answer, Kind, Reached, decide};

#[derive(Clone, Copy, Debug)]
enum Side {
    Set(&'static [(u32, Kind)]),
    Unsure,
    /// Asking for it fails the test.
    Unread,
}

fn set(of: &[(u32, Kind)]) -> Vec<(DeclId, Kind)> {
    of.iter().map(|&(d, kind)| (DeclId::new(d), kind)).collect()
}

fn reached(side: Side) -> Reached {
    match side {
        Side::Set(of) => Reached::Set(set(of)),
        Side::Unsure => Reached::Unsure,
        Side::Unread => panic!("read"),
    }
}

#[test]
fn the_first_path_that_reaches_the_same_answers() {
    use Side::{Set, Unread, Unsure};
    const ONE: &[(u32, Kind)] = &[(1, Member)];
    const TWO: &[(u32, Kind)] = &[(1, Member), (2, Via)];
    const NONE: &[(u32, Kind)] = &[];
    const KEPT: Answer = Answer::Own;
    const MAPPED: Answer = Answer::Mapped;
    for (before, own, mapped, selected, answer) in [
        // The own path answers, also when both would, and the other one is
        // not walked.
        (ONE, Set(ONE), Unread, false, KEPT),
        (ONE, Set(ONE), Unread, true, KEPT),
        (TWO, Set(TWO), Unread, true, KEPT),
        (NONE, Set(NONE), Unread, false, KEPT),
        // The mapped path answers, whether or not the namespace is selected.
        (ONE, Set(NONE), Set(ONE), true, MAPPED),
        (ONE, Set(NONE), Set(ONE), false, MAPPED),
        (TWO, Set(ONE), Set(TWO), true, MAPPED),
        (ONE, Unsure, Set(ONE), true, MAPPED),
        (NONE, Set(ONE), Set(NONE), false, MAPPED),
        // Nothing places a selected namespace for a name that finds nothing.
        (NONE, Unread, Unread, true, Answer::Undecided),
        (NONE, Set(NONE), Set(NONE), true, Answer::Undecided),
        // More, less, another one, or the same in another way.
        (ONE, Set(TWO), Set(TWO), true, Answer::Undecided),
        (TWO, Set(ONE), Set(ONE), true, Answer::Undecided),
        (ONE, Set(&[(2, Member)]), Set(&[(3, Member)]), true, Answer::Undecided),
        (ONE, Set(&[(1, Via)]), Set(&[(1, Via)]), true, Answer::Undecided),
        // A path that the map leaves open answers nothing.
        (ONE, Unsure, Unsure, false, Answer::Undecided),
        (ONE, Set(NONE), Unsure, true, Answer::Undecided),
        (NONE, Unsure, Unsure, false, Answer::Undecided),
    ] {
        let case = (before, own, mapped, selected);
        if matches!(own, Unread) {
            // Decided before either path counts.
            let got = decide(&set(before), &Reached::Unsure, || panic!("read"), selected);
            assert_eq!(got, Some(answer), "{case:?}");
            continue;
        }
        let got = decide(&set(before), &reached(own), || Some(reached(mapped)), selected);
        assert_eq!(got, Some(answer), "{case:?}");
    }
}

#[test]
fn a_walk_without_an_answer_gives_none() {
    let before = set(&[(1, Member)]);
    assert_eq!(decide(&before, &Reached::Set(Vec::new()), || None, true), None);
}
