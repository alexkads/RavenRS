//! One list, shown as a grid, a chart, a month, a timeline and a tree. Nothing but the model changes.

/// The scenarios of Raven Test Studio the app brings, one per file of `tests/e2e/`: the tool
/// gets them when it opens the app with `--e2e-serve`, and the tests play them.
pub const SCENARIOS: [&str; 1] = [include_str!("../tests/e2e/abrir.raventest")];

use ravenrs_app::{BusinessEnum, BusinessObject, ObjectSpace, Value};
use ravenrs_app_report::{
    ANALYTICS_DASHBOARD, ANALYTICS_TILE, AnalyticsModule, PT_BR, REPORT_DEFINITION, ReportWords,
    StoredReportsModule,
};
use ravenrs_app_ui::{App, Language};
use ravenrs_criteria::DateTime;

#[derive(BusinessObject)]
#[object(caption = "Pessoas", navigation = "Plano", icon = "users")]
struct Person {
    #[field(key)]
    id: i64,
    #[field(caption = "Nome", default_property)]
    name: String,
}

#[derive(BusinessEnum)]
enum Situation {
    #[option(code = "open", caption = "Aberta")]
    Open,
    #[option(code = "late", caption = "Atrasada")]
    Late,
    #[option(code = "done", caption = "Concluída")]
    Done,
}

#[derive(BusinessObject)]
#[object(caption = "Tarefas", navigation = "Plano", icon = "list")]
#[state_machine(
    field = "state",
    transition("open", "late", "Atrasar"),
    transition("open", "done", "Concluir"),
    transition("late", "done", "Concluir atrasada")
)]
#[appearance(names = "cost", criteria = "[state] = 'done'", enabled = false)]
#[reminder(field = "remind_at")]
#[editor_setting(ChartSettings(Argument = "owner", Series = "cost:Sum"))]
#[editor_setting(CalendarSettings(Tone = "state"), SchedulerSettings(Tone = "state"))]
#[variant(id = "grid", caption = "Lista")]
#[variant(id = "chart", caption = "Gráfico", editor = "Chart")]
#[variant(id = "month", caption = "Mês", editor = "Calendar")]
#[variant(id = "timeline", caption = "Linha do tempo", editor = "Scheduler")]
#[variant(id = "tree", caption = "Árvore", editor = "Tree")]
struct Task {
    #[field(key)]
    id: i64,
    #[field(caption = "Título", default_property)]
    title: String,
    #[field(caption = "Responsável", reference = "Person")]
    owner: Option<i64>,
    #[field(caption = "Dentro de", reference = "Task")]
    parent: Option<i64>,
    #[field(caption = "Início")]
    starts: Option<DateTime>,
    #[field(caption = "Fim")]
    ends: Option<DateTime>,
    #[field(caption = "Custo", money)]
    cost: i64,
    #[field(caption = "Situação")]
    state: Situation,
    #[field(caption = "Lembrar em", no_list)]
    remind_at: Option<DateTime>,
}

fn seed(space: &mut dyn ObjectSpace) -> Result<(), String> {
    let wrong = |error: ravenrs_app::SpaceError| error.to_string();
    for (id, name) in [(1.0, "Ana"), (2.0, "Bia")] {
        let mut person = space.new_object("Person").map_err(wrong)?;
        person.set("id", id);
        person.set("name", name);
        space.save(person).map_err(wrong)?;
    }
    let first =
        DateTime::now().days - i64::from(ravenrs_widgets::Date::from_days(DateTime::now().days).day()) + 1;
    let tasks = [
        (10.0, "Obra", 1.0, None, 1, 20, 500_000.0, "open"),
        (11.0, "Fundação", 1.0, Some(10.0), 2, 8, 200_000.0, "late"),
        (12.0, "Paredes", 2.0, Some(10.0), 9, 15, 150_000.0, "open"),
        (13.0, "Telhado", 2.0, Some(10.0), 16, 20, 150_000.0, "open"),
    ];
    for (id, title, owner, parent, from, to, cost, state) in tasks {
        let moment = |day: i64| Value::Date(DateTime { days: first + day - 1, seconds: 9 * 3600 });
        let mut task = space.new_object("Task").map_err(wrong)?;
        task.set("id", id);
        task.set("title", title);
        task.set("owner", owner);
        task.set("parent", parent.map_or(Value::Null, Value::Number));
        task.set("starts", moment(from));
        task.set("ends", moment(to));
        task.set("cost", cost);
        task.set("state", state);
        if id == 11.0 {
            // Comes up by itself half a minute after opening.
            let soon = ravenrs_app::local_now();
            task.set("remind_at", Value::Date(DateTime { seconds: (soon.seconds + 30).min(86_399), ..soon }));
        }
        space.save(task).map_err(wrong)?;
    }
    // A report with its first layout, and a panel, both people's to change from here on.
    let mut report = space.new_object(REPORT_DEFINITION).map_err(wrong)?;
    report.set("name", "Custos por tarefa");
    report.set("target_entity", "Task");
    space.save(report).map_err(wrong)?;
    let mut panel = space.new_object(ANALYTICS_DASHBOARD).map_err(wrong)?;
    panel.set("name", "Visão geral");
    let key = panel.get("id");
    space.save(panel).map_err(wrong)?;
    let tiles = [
        ("Custo total", "number", "", "cost:Sum"),
        ("Tarefas", "number", "", ""),
        ("Custo por responsável", "bar", "owner", "cost:Sum"),
        ("Custo por situação", "doughnut", "state", "cost:Sum"),
    ];
    for (at, (title, kind, argument, series)) in tiles.into_iter().enumerate() {
        let mut tile = space.new_object(ANALYTICS_TILE).map_err(wrong)?;
        tile.set("dashboard_id", key.clone());
        tile.set("title", title);
        tile.set("position", at as f64);
        tile.set("target_entity", "Task");
        tile.set("kind", kind);
        tile.set("argument", argument);
        tile.set("series", series);
        space.save(tile).map_err(wrong)?;
    }
    Ok(())
}

/// The window, with some records to start from.
pub fn app() -> ravenrs::prelude::AnyView {
    App::new("Raven Plano")
        .language(Language::BrazilianPortuguese)
        .entity::<Task>()
        .entity::<Person>()
        .module(StoredReportsModule::new(ReportWords::pt_br()))
        .module(AnalyticsModule::new(ReportWords::pt_br()))
        .translation("pt-BR", PT_BR)
        .seed(seed)
        .into_view()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ravenrs_app_ui::{CALENDAR_EDITOR, CHART_EDITOR, SCHEDULER_EDITOR, TREE_EDITOR};

    /// A name no editor has would show the grid, and nothing would say so.
    #[test]
    fn the_ways_to_see_the_list_name_editors_that_exist() {
        let task = Task::entity_info();
        task.check().expect("valid");
        let editors: Vec<Option<&str>> = task.variants.iter().map(|way| way.editor.as_deref()).collect();
        assert_eq!(
            editors,
            [None, Some(CHART_EDITOR), Some(CALENDAR_EDITOR), Some(SCHEDULER_EDITOR), Some(TREE_EDITOR)]
        );
    }
}

#[cfg(target_arch = "wasm32")]
mod web_entry {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(start)]
    pub fn start() {
        console_error_panic_hook::set_once();
        wasm_bindgen_futures::spawn_local(async {
            match ravenrs::web::start(super::app(), ravenrs::web::WebOptions::new("raven-canvas")).await {
                Ok(app) => std::mem::forget(app),
                Err(e) => web_sys::console::error_1(&e.to_string().into()),
            }
        });
    }
}
