//! The plugin on a core (#1217): a time that is on stops the machine until it ends, once, and the
//! schedule that does not read is refused.
#![allow(clippy::expect_used, reason = "tests fail loudly")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use jiff::{Timestamp, ToSpan, tz::TimeZone};
use rpw_core::agents::{MachineState, Pause};
use rpw_core::{Ci, CiOptions};
use rpw_plugin_api::CiPlugin;
use rpw_plugin_fleet::{FleetPlugin, PATH};
use serde_json::{Value, json};

fn core(dir: &std::path::Path) -> Arc<Ci> {
    let options = CiOptions { data_dir: Some(dir.to_path_buf()), ..CiOptions::default() };
    let ci = Arc::new(Ci::new(options).expect("a core"));
    ci.add_plugin(Arc::new(FleetPlugin::new()));
    ci.share();
    ci.apply_plugins().expect("on");
    ci
}

fn paused(ci: &Ci, machine: &str, within: Duration) -> Option<Pause> {
    let until = Instant::now() + within;
    while Instant::now() < until {
        if let Some(pause) = ci.machine_pause(machine) {
            return Some(pause);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

#[test]
fn a_time_that_is_on_stops_the_machine_once() {
    let dir = std::env::temp_dir().join(format!("rpw-teste-fleet-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let now = Timestamp::now().to_zoned(TimeZone::system());
    let hour = |hours: i64| now.checked_add(hours.hours()).expect("a time").strftime("%H:%M").to_string();
    let (from, to) = (hour(-2), hour(3));
    let machine = {
        let ci = core(&dir);
        let machine = ci.machines(1, "0").expect("machines")[0].name.clone();
        let wrong = ci.registry().configure("fleet", json!({ "schedule": "oficina de noite" }));
        assert!(wrong.is_err() || !ci.registry().on().iter().any(|p| p.name() == "fleet"));
        let schedule = format!("# bateria\n{machine} {from}-{to} bateria noturna");
        ci.registry().configure("fleet", json!({ "schedule": schedule })).expect("set");
        let pause = paused(&ci, &machine, Duration::from_secs(10)).expect("stopped");
        assert_eq!(pause.state, MachineState::Maintenance);
        assert_eq!((pause.by.as_str(), pause.reason.as_deref()), ("fleet", Some("bateria noturna")));
        assert!(pause.until_ms.is_some_and(|until| until > now.timestamp().as_millisecond()));

        let route = on(&ci).routes().into_iter().find(|route| route.path == PATH).expect("a route");
        let said: Value =
            serde_json::from_slice(&(route.handler)(&rpw_plugin_api::HttpRequest::default()).body)
                .expect("json");
        assert_eq!(said["next"][0]["machine"], machine.as_str());
        assert_eq!(said["next"][0]["until_ms"], json!(pause.until_ms));
        ci.resume_machine(&machine, "ana").expect("on");
        machine
    };
    // Somebody put it back in the middle of the time: the server that starts again leaves it so.
    let ci = core(&dir);
    assert_eq!(paused(&ci, &machine, Duration::from_secs(3)), None);
    drop(ci);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The plugin the core has on, to read its routes.
fn on(ci: &Ci) -> Arc<dyn CiPlugin> {
    ci.registry().on().into_iter().find(|plugin| plugin.name() == "fleet").expect("fleet on")
}
