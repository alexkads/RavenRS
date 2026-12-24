//! States, a reminder, and what the editors of a list are told, declared on the struct.
#![allow(clippy::expect_used)]

use ravenrs_app::*;
use ravenrs_criteria::DateTime;

// The records of `examples/quick-plan`, as it declares them.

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

/// The same records with nothing but the builder, as the example had them.
fn built_plan() -> [EntityInfo; 2] {
    let person = EntityInfo::new("Person")
        .caption("Pessoas")
        .navigation("Plano")
        .icon("users")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("name", FieldKind::Text).caption("Nome").default_property());
    let state = vec![
        EnumOption::new("open", "Aberta"),
        EnumOption::new("late", "Atrasada"),
        EnumOption::new("done", "Concluída"),
    ];
    let task = EntityInfo::new("Task")
        .caption("Tarefas")
        .navigation("Plano")
        .icon("list")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("title", FieldKind::Text).caption("Título").default_property())
        .field(FieldInfo::new("owner", FieldKind::Reference("Person".into())).caption("Responsável"))
        .field(FieldInfo::new("parent", FieldKind::Reference("Task".into())).caption("Dentro de"))
        .field(FieldInfo::new("starts", FieldKind::DateTime).caption("Início"))
        .field(FieldInfo::new("ends", FieldKind::DateTime).caption("Fim"))
        .field(FieldInfo::new("cost", FieldKind::Money).caption("Custo"))
        .field(FieldInfo::new("state", FieldKind::Enum(state)).caption("Situação"))
        .field(FieldInfo::new("remind_at", FieldKind::DateTime).caption("Lembrar em").in_list(false))
        .state_machine(
            StateMachine::new("state")
                .state("open", "Aberta")
                .state("late", "Atrasada")
                .state("done", "Concluída")
                .transition("open", "late", "Atrasar")
                .transition("open", "done", "Concluir")
                .transition("late", "done", "Concluir atrasada"),
        )
        .state_appearance("state", "done", AppearanceRule::new("appearance0", ["cost"]).enabled(false))
        .reminder(Reminder::new("remind_at"))
        .editor_setting("ChartSettings", "Argument", "owner")
        .editor_setting("ChartSettings", "Series", "cost:Sum")
        .editor_setting("CalendarSettings", "Tone", "state")
        .editor_setting("SchedulerSettings", "Tone", "state")
        .variant(ViewVariant::new("grid", "Lista"))
        .variant(ViewVariant::new("chart", "Gráfico").editor("Chart"))
        .variant(ViewVariant::new("month", "Mês").editor("Calendar"))
        .variant(ViewVariant::new("timeline", "Linha do tempo").editor("Scheduler"))
        .variant(ViewVariant::new("tree", "Árvore").editor("Tree"));
    [person, task]
}

/// All that the appearance rules of an entity say: two of them are equal by their ids alone.
fn looks(entity: &EntityInfo) -> Vec<String> {
    let said = |r: &AppearanceRule| {
        let what = (&r.id, r.target, &r.names, &r.context, &r.criteria, r.priority);
        format!("{what:?} {:?}", (r.font, r.back, r.bold, r.enabled, r.visible))
    };
    entity.appearance.iter().map(said).collect()
}

#[test]
fn the_plan_declared_as_structs_is_the_one_the_builder_makes() {
    let declared = [Person::entity_info(), Task::entity_info()];
    let built = built_plan();
    assert_eq!(declared, built);
    assert_eq!(looks(&declared[1]), looks(&built[1]));
    let model = generate_model(&declared).expect("valid");
    assert_eq!(model, generate_model(&built).expect("valid"));
}

#[derive(BusinessEnum)]
enum Review {
    #[option(code = "waiting", caption = "Waiting")]
    Waiting,
    #[option(code = "seen", caption = "Seen")]
    Seen,
}

#[derive(BusinessObject)]
#[state_machine(
    field = "status",
    state("open", "Open"),
    state("paid", "Paid"),
    state("void", "Void"),
    start = "open",
    transition("open", "paid", "Pay", when = "[amount] > 0"),
    transition("paid", "open", "Reverse"),
    transition("open", "void", "Cancel"),
    locked = "paid, void",
    unlocked_with = "paid_on, receipt"
)]
#[state_machine(field = "review", start = "waiting", transition("waiting", "seen", "Mark as seen"))]
#[reminder(field = "due_on", message = "supplier", criteria = "[owner] = ?CurrentUserId")]
#[variant(id = "due", caption = "Due", filter = "[status] = 'open'", editor = "Calendar")]
struct Bill {
    #[field(key)]
    id: i64,
    supplier: String,
    owner: i64,
    #[field(money)]
    amount: i64,
    #[field(date)]
    due_on: Option<DateTime>,
    #[field(date)]
    paid_on: Option<DateTime>,
    receipt: String,
    status: String,
    review: Review,
}

#[test]
fn every_part_of_a_machine_and_of_a_reminder_comes_from_the_struct() {
    let review = vec![EnumOption::new("waiting", "Waiting"), EnumOption::new("seen", "Seen")];
    let built = EntityInfo::new("Bill")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("supplier", FieldKind::Text))
        .field(FieldInfo::new("owner", FieldKind::Integer))
        .field(FieldInfo::new("amount", FieldKind::Money))
        .field(FieldInfo::new("due_on", FieldKind::Date))
        .field(FieldInfo::new("paid_on", FieldKind::Date))
        .field(FieldInfo::new("receipt", FieldKind::Text))
        .field(FieldInfo::new("status", FieldKind::Text))
        .field(FieldInfo::new("review", FieldKind::Enum(review)))
        .state_machine(
            StateMachine::new("status")
                .state("open", "Open")
                .state("paid", "Paid")
                .state("void", "Void")
                .start("open")
                .transition("open", "paid", "Pay")
                .when("[amount] > 0")
                .transition("paid", "open", "Reverse")
                .transition("open", "void", "Cancel")
                .locked("paid")
                .locked("void")
                .unlocked_with(["paid_on", "receipt"]),
        )
        .state_machine(
            StateMachine::new("review")
                .state("waiting", "Waiting")
                .state("seen", "Seen")
                .start("waiting")
                .transition("waiting", "seen", "Mark as seen"),
        )
        .reminder(Reminder::new("due_on").message("supplier").criteria("[owner] = ?CurrentUserId"))
        .variant(ViewVariant::new("due", "Due").filter("[status] = 'open'").editor("Calendar"));
    let declared = Bill::entity_info();
    declared.check().expect("valid");
    assert_eq!(declared, built);
}
