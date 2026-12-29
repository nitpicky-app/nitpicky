use std::process::Command;

fn main() {
    // The page is built into ../dist before tauri-build embeds it (as desktop/app does). Needs `npm install` in desktop/setup once.
    for p in ["../ui", "../package.json", "../vite.config.ts", "../tsconfig.json", "../package-lock.json", "../../../extension/styles", "../../../extension/lib/ui/Wordmark.svelte", "../../app/src-tauri/icons"] {
        println!("cargo:rerun-if-changed={p}");
    }
    let ok = Command::new("cmd").args(["/C", "npm run build"]).current_dir("..").status().is_ok_and(|s| s.success());
    assert!(ok, "`npm run build` failed in desktop/setup (run `npm install` there first)");
    tauri_build::build()
}
