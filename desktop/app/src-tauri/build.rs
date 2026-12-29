use std::process::Command;

fn main() {
    // The pages are built into ../dist before tauri-build embeds them, so `cargo build` / `cargo test`
    // never ship a stale page. Needs `npm install` in desktop/app once.
    for p in ["../ui", "../package.json", "../vite.config.ts", "../tsconfig.json", "../package-lock.json", "../../../extension/styles/tokens.css", "../../../extension/styles/motion.css", "../../../extension/styles/base.css", "../../../extension/lib/ui", "../../../extension/lib/uses.ts", "../../../extension/lib/models.ts", "../../../extension/lib/release.ts", "../../../extension/lib/dictation-models.json", "../../../extension/public/model-catalog.js"] {
        println!("cargo:rerun-if-changed={p}");
    }
    let ok = Command::new("cmd").args(["/C", "npm run build"]).current_dir("..").status().is_ok_and(|s| s.success());
    assert!(ok, "`npm run build` failed in desktop/app (run `npm install` there first)");
    // DirectML.dll and d3d12.dll are loaded when a graphics card is first used, not when the app starts: a computer without DirectML.dll (Windows 10 before
    // 1903, the installer's fallback bundle) still starts the app, which then offers no card (nitpicky_engine::directml_available).
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        for arg in ["/DELAYLOAD:DirectML.dll", "/DELAYLOAD:d3d12.dll", "delayimp.lib"] {
            println!("cargo:rustc-link-arg-bins={arg}");
        }
    }
    tauri_build::build()
}
