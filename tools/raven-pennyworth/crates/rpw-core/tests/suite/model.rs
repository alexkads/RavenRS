use std::time::{Duration, Instant};

use ravenrs_flows::ManualClock;
use rpw_core::JobSpec;
use rpw_plugin_api::{Attachment, BuildRequest, BuildStatus};
use serde_json::json;

use crate::common::{ci_at, ready};

const DAY: i64 = 24 * 60 * 60 * 1000;

fn ready_at(clock: &ManualClock) -> rpw_core::Ci {
    let ci = ci_at(clock);
    ci.add_plugin(std::sync::Arc::new(rpw_plugin_api::testing::Fake::new(rpw_plugin_api::Point::Step)));
    ci.add_plugin(std::sync::Arc::new(rpw_plugin_api::testing::Fake::new(
        rpw_plugin_api::Point::PipelineFormat,
    )));
    ci.apply_plugins().expect("on");
    ci
}

#[test]
fn a_job_in_a_path_is_in_its_folder_and_the_folders_above() {
    let ci = ready();
    ci.save_job(JobSpec::new("apps/site", "fake-lines", "Build: ok")).expect("saved");
    ci.save_job(JobSpec::new("apps/web/painel", "fake-lines", "Build: ok")).expect("saved");
    ci.save_job(JobSpec::new("solto", "fake-lines", "Build: ok")).expect("saved");
    ci.set_folder_title("apps", "Aplicativos").expect("named");
    let folders = ci.folders().expect("listed");
    let paths: Vec<(&str, Option<&str>, Vec<&str>)> = folders
        .iter()
        .map(|f| (f.path.as_str(), f.title.as_deref(), f.jobs.iter().map(String::as_str).collect()))
        .collect();
    assert_eq!(
        paths,
        [
            ("", None, vec!["solto"]),
            ("apps", Some("Aplicativos"), vec!["apps/site"]),
            ("apps/web", None, vec!["apps/web/painel"]),
        ]
    );
    assert!(ci.save_job(JobSpec::new("apps/../x", "fake-lines", "")).is_err(), "no way out of a folder");
    assert!(ci.save_job(JobSpec::new("a b", "fake-lines", "")).is_err());
}

#[test]
fn the_stages_come_in_the_order_of_the_pipeline_with_each_step_status() {
    let ci = ready();
    ci.save_job(JobSpec::new(
        "site",
        "fake-lines",
        "Build: compila\nBuild: empacota\nTeste: !fail\nFim: nunca",
    ))
    .expect("saved");
    let number = ci.request_build(BuildRequest::new("site", "teste")).expect("asked").number;
    let before = ci.stages("site", number).expect("stages");
    assert!(before.iter().all(|stage| stage.status == "pending"));
    ci.work_until_idle("e1").expect("runs");
    let stages = ci.stages("site", number).expect("stages");
    let names: Vec<(&str, &str, usize)> =
        stages.iter().map(|s| (s.name.as_str(), s.status.as_str(), s.steps.len())).collect();
    assert_eq!(names, [("Build", "done", 2), ("Teste", "failed", 1), ("Fim", "pending", 1)]);
    assert_eq!(stages[1].steps[0].error.as_deref(), Some("o eco falhou, como pedido"));
    let build = ci.build("site", number).expect("kept");
    assert_eq!(build.status, BuildStatus::Failed);
    assert_eq!(build.reason.as_deref(), Some("o passo step-3 falhou: o eco falhou, como pedido"));
}

/// The status of each stage of build 1 of `job`, with those of its steps.
fn statuses(ci: &rpw_core::Ci, job: &str) -> Vec<(String, Vec<String>)> {
    let stages = ci.stages(job, 1).expect("stages");
    stages.into_iter().map(|s| (s.status, s.steps.into_iter().map(|step| step.status).collect())).collect()
}

fn said(stages: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
    let owned = |s: &&str| (*s).to_owned();
    stages.iter().map(|(stage, steps)| ((*stage).to_owned(), steps.iter().map(owned).collect())).collect()
}

/// While a step runs, it and its stage are `running` and the ones after it still wait; cancelled in
/// the middle, it is `cancelled` (#1164).
#[test]
fn a_step_is_running_while_it_runs_and_cancelled_when_its_build_is() {
    let ci = ready();
    ci.save_job(JobSpec::new("longo", "fake-lines", "A: ~60000\nA: depois\nB: fim")).expect("saved");
    ci.request_build(BuildRequest::new("longo", "teste")).expect("asked");
    assert!(ci.stages("longo", 1).expect("stages")[0].steps[0].started_ms.is_none());
    std::thread::scope(|scope| {
        scope.spawn(|| ci.work_until_idle("e1").expect("runs"));
        let until = Instant::now() + Duration::from_secs(20);
        while statuses(&ci, "longo")[0].0 == "pending" && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        let seen = (statuses(&ci, "longo"), ci.stages("longo", 1).expect("stages")[0].steps[0].started_ms);
        // Before any assert: one that fails would wait for the step to end.
        ci.cancel("longo", 1, "chega").expect("asked");
        assert_eq!(seen.0, said(&[("running", &["running", "pending"]), ("pending", &["pending"])]));
        assert!(seen.1.is_some(), "it says when it started");
    });
    assert_eq!(ci.build("longo", 1).expect("kept").status, BuildStatus::Cancelled);
    let after = statuses(&ci, "longo");
    assert_eq!(after[0].1[0], "cancelled", "{after:?}");
    assert!(after.iter().all(|(stage, _)| stage != "running"), "{after:?}");
}

#[test]
fn keeping_two_builds_forgets_the_first_with_what_it_left() {
    let ci = ready();
    ci.save_job(JobSpec::new("site", "fake-lines", "Build: ok").keep_builds(2).every_request())
        .expect("saved");
    let first = ci.request_build(BuildRequest::new("site", "um")).expect("asked").number;
    ci.work_until_idle("e1").expect("runs");
    let id = ci
        .attach("site", first, &Attachment::new("resumo", "resumo.md", "text/markdown", b"# ok".to_vec()))
        .expect("kept");
    assert_eq!(ci.attachment_bytes(id).expect("bytes"), b"# ok");
    for cause in ["dois", "três"] {
        ci.request_build(BuildRequest::new("site", cause)).expect("asked");
        ci.work_until_idle("e1").expect("runs");
    }
    let numbers: Vec<u64> = ci.builds("site").expect("listed").iter().map(|b| b.number).collect();
    assert_eq!(numbers, [3, 2]);
    assert!(ci.build("site", first).is_err());
    assert!(ci.attachments("site", first).expect("listed").is_empty());
    assert!(ci.attachment_bytes(id).is_err(), "the bytes went with it");
}

#[test]
fn keeping_one_day_forgets_older_builds_when_the_clock_moves() {
    let clock = ManualClock::at(0);
    let ci = ready_at(&clock);
    ci.save_job(JobSpec::new("site", "fake-lines", "Build: ok").keep_days(1).every_request()).expect("saved");
    ci.request_build(BuildRequest::new("site", "velho")).expect("asked");
    ci.work_until_idle("e1").expect("runs");
    clock.advance(2 * DAY);
    ci.request_build(BuildRequest::new("site", "novo")).expect("asked");
    ci.work_until_idle("e1").expect("runs");
    let causes: Vec<String> = ci.builds("site").expect("listed").into_iter().map(|b| b.cause).collect();
    assert_eq!(causes, ["novo"]);
    assert_eq!(ci.prune().expect("prunes"), 0, "nothing more to forget");
}

#[test]
fn an_attachment_keeps_its_summary_for_the_screens() {
    let ci = ready();
    ci.save_job(JobSpec::new("site", "fake-lines", "Build: ok")).expect("saved");
    let number = ci.request_build(BuildRequest::new("site", "teste")).expect("asked").number;
    let junit = Attachment::new("junit", "relatorio.xml", "application/xml", b"<testsuite/>".to_vec())
        .summary(json!({ "passed": 41, "failed": 1 }));
    ci.attach("site", number, &junit).expect("kept");
    let kept = ci.attachments("site", number).expect("listed");
    assert_eq!((kept[0].kind.as_str(), kept[0].size), ("junit", 12));
    assert_eq!(kept[0].summary["failed"], 1);
}
