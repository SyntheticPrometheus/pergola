//! The generated API reference is part of the tree, so `cargo test` owns it.
//!
//! `docs/API-REFERENCE.md` cites a file:line for every command. A commit that
//! shifts lines in `daemon.rs` without regenerating the page makes those
//! citations point at the wrong code, and the only thing that noticed was the
//! 12-hour `pergola-soak` health row (task #732: 9c1fd2a added tests above the
//! dispatch, the page still named the old lines). Running the generator's own
//! `--check` from the test suite means the drift fails where the change is made.
//!
//! A missing python3 skips the test rather than failing it: the check needs an
//! interpreter, and this crate's build must not depend on one.

use std::path::Path;
use std::process::Command;

#[test]
fn api_reference_matches_the_source() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crates/pergola has a grandparent")
        .to_path_buf();
    let script = root.join("scripts").join("api-reference.py");
    if !script.is_file() {
        eprintln!("skipped: {} is not in this tree", script.display());
        return;
    }
    if Command::new("python3").arg("--version").output().is_err() {
        eprintln!("skipped: python3 is not on PATH");
        return;
    }

    let out = Command::new("python3")
        .arg(&script)
        .arg("--check")
        .current_dir(&root)
        .output()
        .expect("run the API reference check");
    let mut report = String::from_utf8_lossy(&out.stdout).into_owned();
    report.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(
        out.status.success(),
        "docs/API-REFERENCE.md is stale; run scripts/api-reference.py and commit the page\n{report}"
    );
}
