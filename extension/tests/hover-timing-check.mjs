// The extension's hover timings must equal the desktop app's. node extension/tests/hover-timing-check.mjs
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const js = readFileSync(join(root, "extension", "public", "content.js"), "utf8");
const rust = readFileSync(join(root, "desktop", "win", "src", "hover.rs"), "utf8");
const pick = (text, re) => Number(text.match(re)?.[1]);
const want = { open: pick(rust, /HOVER_OPEN: Duration = Duration::from_millis\((\d+)\)/), close: pick(rust, /HOVER_CLOSE: Duration = Duration::from_millis\((\d+)\)/) };
const got = { open: pick(js, /const HOVER_OPEN_MS = (\d+);/), close: pick(js, /const HOVER_CLOSE_MS = (\d+);/) };
const same = Number.isFinite(want.open + want.close + got.open + got.close) && want.open === got.open && want.close === got.close;
console.log(`${same ? "PASS" : "FAIL"} hover timings: extension ${JSON.stringify(got)}, desktop ${JSON.stringify(want)}`);
process.exit(same ? 0 : 1);
