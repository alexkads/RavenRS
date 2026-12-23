//! The throttle, by a clock the test moves.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier, Weak};
use std::time::Duration;

use ravenrs_progress::{Progress, Recorder, Throttle};

/// A clock in milliseconds that only the test moves.
#[derive(Default)]
struct Clock(Arc<AtomicU64>);

impl Clock {
    fn at(&self, ms: u64) {
        self.0.store(ms, Ordering::Relaxed);
    }
}

/// `listener`, told at most once in each 100 ms of `clock`.
fn throttled<P: Progress<u64>>(clock: &Clock, listener: P) -> Throttle<u64, P> {
    let ms = clock.0.clone();
    let read = move || Duration::from_millis(ms.load(Ordering::Relaxed));
    Throttle::with_clock(listener, Duration::from_millis(100), read)
}

/// A throttle that its own listener can reach.
type Answered = Throttle<u64, Box<dyn Progress<u64>>>;

/// A throttle whose listener, when it hears the 1, does `answer` to the throttle itself.
fn answered(answer: fn(&Answered)) -> (Arc<Answered>, Recorder<u64>) {
    let heard = Recorder::new();
    let throttle = Arc::new_cyclic(|own: &Weak<Answered>| {
        let (own, kept) = (own.clone(), heard.clone());
        let listener = move |value: u64| {
            kept.report(value);
            if value == 1
                && let Some(throttle) = own.upgrade()
            {
                answer(&throttle);
            }
        };
        throttled(&Clock::default(), Box::new(listener) as Box<dyn Progress<u64>>)
    });
    (throttle, heard)
}

/// Does `work` on another thread, and fails when it never comes back, as when it waits for itself. Only
/// that failure takes the whole minute.
fn comes_back(work: impl FnOnce() + Send + 'static) {
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        work();
        let _ = done.send(());
    });
    assert!(ended.recv_timeout(Duration::from_secs(60)).is_ok(), "the work never came back");
}

#[test]
fn ten_values_a_second_go_through_and_the_last_always_arrives() {
    let (clock, heard) = (Clock::default(), Recorder::new());
    let throttle = throttled(&clock, heard.clone());
    for ms in 0..1_000 {
        clock.at(ms);
        throttle.report(ms);
    }
    assert_eq!(heard.take(), [0, 100, 200, 300, 400, 500, 600, 700, 800, 900]);
    drop(throttle);
    assert_eq!(heard.heard(), [999], "the last, with the work over");
}

#[test]
fn flush_tells_the_value_held_once_and_starts_the_interval_again() {
    let (clock, heard) = (Clock::default(), Recorder::new());
    let throttle = throttled(&clock, heard.clone());
    (1..=3).for_each(|now| throttle.report(now));
    clock.at(50);
    throttle.flush();
    throttle.flush();
    assert_eq!(heard.heard(), [1, 3]);
    clock.at(149);
    throttle.report(4);
    assert_eq!(heard.heard(), [1, 3], "99 ms after the flush");
    clock.at(150);
    throttle.report(5);
    drop(throttle);
    assert_eq!(heard.heard(), [1, 3, 5], "the 4 is older than the 5, so it never comes");
}

#[test]
fn a_clock_set_back_does_not_hold_the_values() {
    let (clock, heard) = (Clock::default(), Recorder::new());
    let throttle = throttled(&clock, heard.clone());
    clock.at(3_600_000);
    throttle.report(1);
    clock.at(0);
    throttle.report(2);
    assert_eq!(heard.heard(), [1, 2]);
}

#[test]
fn what_a_listener_reports_to_its_own_throttle_is_held() {
    let (throttle, heard) = answered(|throttle| throttle.report(2));
    let work = throttle.clone();
    comes_back(move || work.report(1));
    assert_eq!(heard.heard(), [1]);
    drop(throttle);
    assert_eq!(heard.heard(), [1, 2]);
}

#[test]
fn a_flush_while_a_value_is_told_goes_right_after_it() {
    let (throttle, heard) = answered(|throttle| {
        throttle.report(2);
        throttle.flush();
    });
    let work = throttle.clone();
    comes_back(move || work.report(1));
    assert_eq!(heard.heard(), [1, 2], "before the end of the interval and of the throttle");
}

#[test]
fn a_thread_does_not_wait_for_a_listener_busy_with_another() {
    let (clock, heard) = (Clock::default(), Recorder::new());
    let meeting = Arc::new(Barrier::new(2));
    let (kept, met) = (heard.clone(), meeting.clone());
    let listener = move |value: u64| {
        kept.report(value);
        if value == 1 {
            met.wait();
            met.wait();
        }
    };
    let throttle = Arc::new(throttled(&clock, listener));
    let (first, second) = (throttle.clone(), throttle.clone());
    let busy = std::thread::spawn(move || first.report(1));
    meeting.wait();
    // The listener has the 1 and has not come back, and the interval is over.
    clock.at(100);
    comes_back(move || (2..=3).for_each(|now| second.report(now)));
    assert_eq!(heard.heard(), [1]);
    meeting.wait();
    busy.join().unwrap();
    drop(throttle);
    assert_eq!(heard.heard(), [1, 3]);
}

#[test]
fn a_listener_that_panicked_is_told_nothing_more() {
    let (clock, heard) = (Clock::default(), Recorder::new());
    let kept = heard.clone();
    let listener = move |value: u64| {
        kept.report(value);
        assert_ne!(value, 2, "the listener breaks here");
    };
    let throttle = throttled(&clock, listener);
    throttle.report(1);
    clock.at(100);
    assert!(catch_unwind(AssertUnwindSafe(|| throttle.report(2))).is_err());
    // The work goes on: neither its next value nor the end of the throttle calls the listener again.
    clock.at(200);
    throttle.report(3);
    drop(throttle);
    assert_eq!(heard.heard(), [1, 2]);
}
