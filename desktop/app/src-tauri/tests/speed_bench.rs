//! `nitpicky-app --speed-bench <threads>` runs the speed test alone and prints it as one JSON line (no window, no tray):
//! machine.rs runs it in a child of the app because the models own the app's ONNX Runtime environment.
use std::process::Command;

#[test]
fn the_app_prints_the_speed_test_and_exits() {
    let start = std::time::Instant::now();
    let out = Command::new(env!("CARGO_BIN_EXE_nitpicky-app")).args(["--speed-bench", "2"]).output().expect("start the app");
    // About 0.5 s on an idle computer; the bound leaves room for a busy one (other jobs run beside the tests).
    assert!(start.elapsed().as_secs_f64() < 2.5, "took {:?}", start.elapsed());
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let line: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON line");
    for key in ["single", "multi", "memGbps"] {
        assert!(line[key].as_f64().is_some_and(|v| v > 0.0), "{key} in {line}");
    }
}
