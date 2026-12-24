use ravenrs_app::BusinessObject;

#[derive(BusinessObject)]
#[editor_setting(Argument = "owner")]
struct Task {
    #[field(key)]
    id: i64,
    owner: String,
}

fn main() {}
