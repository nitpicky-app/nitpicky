// Writes answers.json: what Nitpicky Standard says about every text in the video, at each step while its suggestions are accepted one by one.
//   node answers.mjs <nitpicky-engine-cli.exe> <folder of the Standard model>
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const [cli, model] = process.argv.slice(2), here = import.meta.dirname, dir = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-answers-"));
const TEXTS = JSON.parse(fs.readFileSync(path.join(here, "texts.json"), "utf8"));
const answers = {};
for (let todo = Object.values(TEXTS); todo.length;) {
  fs.writeFileSync(path.join(dir, "in.json"), JSON.stringify(todo.map((text) => ({ op: "check", text }))));
  execFileSync(cli, ["check", model, path.join(dir, "in.json"), path.join(dir, "out.json")], { env: { ...process.env, NITPICKY_THREADS: "4" } });
  const out = JSON.parse(fs.readFileSync(path.join(dir, "out.json"), "utf8"));
  todo.forEach((text, i) => { answers[text] = out[i].suggestions; });
  todo = todo.flatMap((text) => answers[text].slice(0, 1).map((s) => text.slice(0, s.start) + s.replacement + text.slice(s.end))).filter((text) => !(text in answers));
}
fs.rmSync(dir, { recursive: true });
fs.writeFileSync(path.join(here, "answers.json"), JSON.stringify(answers, null, 1) + "\n");
for (const [text, list] of Object.entries(answers)) console.log(`${JSON.stringify(text)}\n   ${list.map((s) => `${s.replacement} (${s.reason})`).join(" | ") || "nothing to fix"}`);
