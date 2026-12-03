//! The clock on the wall, read the same way on the desktop and in a browser.
//!
//! [`std::time::SystemTime::now`] panics on `wasm32-unknown-unknown`, so an app that only wants to
//! know what time it is had to ask in two ways. Inside a view, read it with `BuildCx::wall_ms`,
//! which a test can set; this is for code with no view around it.

/// Milliseconds since 1970-01-01 in UTC, negative before it: the system's clock, or the page's in a
/// browser. It may jump when the system's clock is set, so it is for telling an instant, not for
/// measuring how long something takes.
///
/// ```
/// let now = ravenrs_core::clock::wall_ms();
/// assert!(now > 1_700_000_000_000.0, "after 2023");
/// ```
#[cfg(not(target_arch = "wasm32"))]
pub fn wall_ms() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(since) => since.as_secs_f64() * 1000.0,
        Err(before) => before.duration().as_secs_f64() * -1000.0,
    }
}

/// Milliseconds since 1970-01-01 in UTC, negative before it: the page's clock.
#[cfg(target_arch = "wasm32")]
pub fn wall_ms() -> f64 {
    js_sys::Date::now()
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn it_is_the_systems_clock() {
        let system = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as f64;
        assert!((super::wall_ms() - system).abs() < 1000.0);
    }
}
