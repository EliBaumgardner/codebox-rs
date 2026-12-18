//! Where the tests find fixtures that hold a project's own trees and prompts. They are kept out of the
//! repository (`tests/fixtures/private/` is ignored) and recorded by `tests/fixtures/record_private.py`;
//! a test that needs them says so and stops when they are missing.

use std::path::PathBuf;

pub fn private_fixtures(part: &str) -> Option<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/private")
        .join(part);
    if dir.exists() {
        return Some(dir);
    }
    eprintln!(
        "skipped: {} is missing; record it with tests/fixtures/record_private.py (tests/fixtures/README.md)",
        dir.display()
    );
    None
}
