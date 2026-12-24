use ravenrs_app::BusinessObject;

#[derive(BusinessObject)]
#[state_machine(field = "state", state("open", "Open"), transition("open", "done", "Finish"))]
struct Task {
    #[field(key)]
    id: i64,
    state: String,
}

fn main() {}
