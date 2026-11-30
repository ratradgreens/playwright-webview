//! A release build with `automation` and without `allow-release-builds` must fail to compile with
//! the gate's message. Run with `cargo test -p playwright-webview-compile-fail -- --ignored`
//! (it builds in release mode, which takes a while).

use std::process::Command;

#[test]
#[ignore = "release build; run in CI or with --ignored"]
fn release_build_with_automation_is_refused() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let target = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/release-gate");
    let out = Command::new(env!("CARGO"))
        .current_dir(root)
        .args(["build", "--release", "-p", "playwright-webview", "--features", "automation", "--target-dir", target])
        .output()
        .expect("run cargo");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "release build with automation must fail");
    assert!(stderr.contains("refused in release builds"), "unexpected error output:\n{stderr}");
}
