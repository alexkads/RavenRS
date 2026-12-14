//! The scenarios of `tests/e2e/`, played in this process on the same session the panel serves
//! with `--e2e-serve`: what Raven Test Studio runs, with no channel and no other process.
#![allow(clippy::panic, reason = "a scenario that fails says why")]
#![cfg(not(target_arch = "wasm32"))]

#[test]
fn every_scenario_of_tests_e2e_passes() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(ravenrs_e2e_wire::FOLDER);
    let scenarios = ravenrs_e2e_wire::check_folder(&folder, &rpw_painel::e2e::SCENARIOS)
        .unwrap_or_else(|why| panic!("{why}"));
    for (n, scenario) in scenarios.into_iter().enumerate() {
        let dir = rpw_painel::e2e::folder(&format!("cenario-{n}"));
        let mut session = rpw_painel::e2e::session(&dir).unwrap_or_else(|why| panic!("{why}"));
        scenario.play(&mut session).unwrap_or_else(|why| panic!("{why}"));
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Those of a server with nobody in it (#1173): the first access, and a code that is not its own.
#[test]
fn the_scenarios_of_the_first_access_pass_on_a_new_server() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(ravenrs_e2e_wire::FOLDER)
        .join("primeiro-acesso");
    let scenarios = ravenrs_e2e_wire::check_folder(&folder, &rpw_painel::e2e::NEW_SERVER_SCENARIOS)
        .unwrap_or_else(|why| panic!("{why}"));
    for (n, scenario) in scenarios.into_iter().enumerate() {
        let dir = rpw_painel::e2e::folder(&format!("cenario-novo-{n}"));
        let mut session = rpw_painel::e2e::new_server_session(&dir).unwrap_or_else(|why| panic!("{why}"));
        scenario.play(&mut session).unwrap_or_else(|why| panic!("{why}"));
        drop(session);
        assert!(!dir.join("primeiro-acesso").exists(), "the code is over with the first administrator");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The scenarios a plugin brings for its own screens, played as a test of the plugin's crate
/// does it: the demonstration's page Travas and tab Cobertura (#919).
#[test]
fn the_scenarios_a_plugin_brings_play_with_the_plugin_on() {
    let plugin: std::sync::Arc<dyn rpw_plugin_api::CiPlugin> =
        std::sync::Arc::new(rpw_painel::e2e::Demonstracao);
    let played = rpw_painel::e2e::play_plugin_scenarios(&plugin).unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(played, 1);
    assert!(
        rpw_painel::e2e::all_scenarios().len() > rpw_painel::e2e::SCENARIOS.len(),
        "the tool sees the plugin's too"
    );
}
