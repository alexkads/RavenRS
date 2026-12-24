//! What implements the trait on its own, and the adapters that remember nothing.

use std::sync::{Arc, Mutex};

use ravenrs_progress::{Count, Fraction, Map, Progress, Recorder, Silent, Sub, Tee};

/// Work that knows nothing about who listens.
fn copy(files: u64, progress: &dyn Progress<Count>) {
    (1..=files).for_each(|done| progress.report(Count::new(done, files)));
}

#[test]
fn a_closure_is_a_progress_with_nothing_around_it() {
    let heard = Mutex::new(Vec::new());
    copy(3, &|count: Count| heard.lock().unwrap().push(count.done));
    assert_eq!(*heard.lock().unwrap(), [1, 2, 3]);
}

#[test]
fn the_pointers_to_a_progress_are_progresses_and_adapters_go_around_them() {
    let heard = Recorder::new();
    let given: &dyn Progress<Count> = &heard;
    copy(1, &Tee::new(given, Silent));
    let shared: Arc<dyn Progress<Count>> = Arc::new(heard.clone());
    copy(1, &Tee::new(shared.clone(), Silent));
    copy(1, &Arc::new(heard.clone()));
    let boxed: Box<dyn Progress<Count>> = Box::new(shared);
    copy(1, &Tee::new(boxed, Silent));
    assert_eq!(heard.heard(), [Count::new(1, 1); 4]);
}

#[test]
fn silent_takes_any_value() {
    copy(1_000, &Silent);
    Silent.report("text");
    Silent.report(vec![Fraction::doing("connecting")]);
}

#[test]
fn tee_tells_both_and_the_first_before_the_second() {
    let heard = Recorder::new();
    let named = |name: &'static str| Map::new(heard.clone(), move |count: Count| (name, count.done));
    copy(2, &Tee::new(named("first"), named("second")));
    assert_eq!(heard.heard(), [("first", 1), ("second", 1), ("first", 2), ("second", 2)]);
}

#[test]
fn map_turns_bytes_into_what_a_bar_shows() {
    let bar = Recorder::new();
    copy(4, &Map::new(bar.clone(), |count: Count| Fraction::new(count.fraction(), "model.bin")));
    assert_eq!(bar.heard(), [0.25, 0.5, 0.75, 1.0].map(|done| Fraction::new(done, "model.bin")));
}

#[test]
fn a_piece_of_the_bar_ends_exactly_where_the_next_begins() {
    let bar = Recorder::new();
    let mut start = 0.0;
    for end in [0.1, 0.3, 0.7, 1.0] {
        let piece = Sub::new(bar.clone(), start..end);
        piece.report(Fraction::new(0.0, ""));
        piece.report(Fraction::new(1.0, ""));
        start = end;
    }
    let done: Vec<_> = bar.take().iter().filter_map(Fraction::done).collect();
    assert_eq!(done, [0.0, 0.1, 0.1, 0.3, 0.3, 0.7, 0.7, 1.0]);

    // A piece inside a piece: the middle of the last quarter.
    Sub::new(Sub::new(bar.clone(), 0.5..1.0), 0.5..1.0).report(Fraction::new(0.5, "inside"));
    assert_eq!(bar.heard(), [Fraction::new(0.875, "inside")]);
}

#[test]
fn a_piece_that_cannot_tell_how_far_it_got_still_says_what_it_does() {
    let bar = Recorder::new();
    Sub::new(bar.clone(), 0.2..0.4).report(Fraction::doing("connecting"));
    assert_eq!(bar.heard(), [Fraction::doing("connecting")]);
}

#[test]
fn a_piece_with_strange_ends_stays_inside_the_bar() {
    let bar = Recorder::new();
    for part in [-1.0..2.0, 0.8..0.2, f32::NAN..f32::NAN, f32::NEG_INFINITY..f32::INFINITY] {
        Sub::new(bar.clone(), part).report(Fraction::new(1.0, ""));
    }
    let done: Vec<_> = bar.heard().iter().filter_map(Fraction::done).collect();
    assert_eq!(done, [1.0, 0.8, 0.0, 1.0]);
}
