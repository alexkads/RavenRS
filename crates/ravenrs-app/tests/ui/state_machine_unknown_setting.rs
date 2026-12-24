use ravenrs_app::BusinessObject;

#[derive(BusinessObject)]
#[state_machine(field = "state", begin = "open")]
struct Task {
    #[field(key)]
    id: i64,
    state: String,
}

fn main() {}
