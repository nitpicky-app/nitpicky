//! A stand-in for the app in the setup's end-to-end test (tests/e2e.mjs): writes its arguments next to itself, then exits, or with
//! `--stay` keeps running (so the test can see setup asking to close a running app).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::write(exe.with_file_name("stand-in-args.txt"), args.join(" "));
    }
    if args.iter().any(|a| a == "--stay") {
        std::thread::sleep(std::time::Duration::from_secs(600));
    }
}
