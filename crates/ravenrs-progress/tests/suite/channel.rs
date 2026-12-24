//! What crosses threads: the channel and the recorder.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use ravenrs_progress::{Channel, Progress, Recorder};

#[test]
fn the_values_of_a_thread_come_out_in_order_on_another() {
    let (progress, values) = Channel::new();
    let work = std::thread::spawn(move || (0..1_000).for_each(|now: u32| progress.report(now)));
    assert!(values.iter().eq(0..1_000));
    work.join().unwrap();
}

#[test]
fn the_work_goes_on_when_nobody_listens_any_more() {
    let wakes = Arc::new(AtomicU32::new(0));
    let counted = wakes.clone();
    let (progress, values) = Channel::new();
    let progress = progress.waking(move || {
        counted.fetch_add(1, Ordering::Relaxed);
    });
    progress.report(1);
    drop(values);
    progress.report(2);
    assert_eq!(wakes.load(Ordering::Relaxed), 1, "woken only for what somebody can read");
}

#[test]
fn whoever_is_woken_finds_the_value_there() {
    let (progress, values) = Channel::new();
    let (seen, values) = (Recorder::new(), Mutex::new(values));
    let screen = seen.clone();
    let progress = progress.waking(move || {
        // A frame takes what came and shows the last.
        if let Some(last) = values.lock().unwrap().try_iter().last() {
            screen.report(last);
        }
    });
    [0.0, 0.5, 1.0].into_iter().for_each(|now: f32| progress.clone().report(now));
    assert_eq!(seen.heard(), [0.0, 0.5, 1.0]);
}

#[test]
fn a_recorder_keeps_what_every_thread_says_in_its_order() {
    let heard = Recorder::new();
    std::thread::scope(|scope| {
        for thread in 0..4 {
            let heard = heard.clone();
            scope.spawn(move || (0..100).for_each(|now: u32| heard.report((thread, now))));
        }
    });
    let all = heard.take();
    assert_eq!(all.len(), 400);
    for thread in 0..4 {
        assert!(all.iter().filter(|(who, _)| *who == thread).map(|(_, now)| *now).eq(0..100));
    }
    assert!(heard.heard().is_empty(), "taken");
}
