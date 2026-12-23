use ravenrs_app::BusinessObject;

#[derive(BusinessObject)]
#[variant(id = "chart", caption = "Chart", editr = "Chart")]
struct Task {
    #[field(key)]
    id: i64,
}

fn main() {}
