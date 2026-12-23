use gridloom_app::initialize_default;

fn main() {
    let state = initialize_default();
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures");
    match state.create_project("Fixtures", root) {
        Ok(summary) => println!("seeded project {}", summary.id),
        Err(err) => {
            eprintln!("seed failed: {} ({})", err.message, err.code);
            std::process::exit(1);
        }
    }
}
