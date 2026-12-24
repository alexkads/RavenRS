use ravenrs_app::BusinessObject;

#[derive(BusinessObject)]
#[reminder(field = "title")]
struct Task {
    #[field(key)]
    id: i64,
    title: String,
}

fn main() {}
