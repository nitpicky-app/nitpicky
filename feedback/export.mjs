// Every report in the live database as CSV files (they open in Excel or Google Sheets): npm run export [-- <out.csv>] (default feedback.csv,
// and the problems users typed in <out>-problems.csv). Needs `wrangler login` once. Add --local to read the local test database instead.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";

// One CSV cell. Anyone can post a report, so a value that would start a formula in Excel or Sheets (= + - @ tab CR) gets a leading apostrophe.
export const cell = (v) => {
  if (v == null) return "";
  const s = /^[=+\-@\t\r]/.test(String(v)) ? `'${v}` : String(v);
  return /[",\n\r]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
};

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const args = process.argv.slice(2);
  const where = args.includes("--local") ? "--local" : "--remote";
  const out = args.find((a) => !a.startsWith("--")) ?? "feedback.csv";
  const wrangler = fileURLToPath(new URL("node_modules/wrangler/bin/wrangler.js", import.meta.url));
  const write = (table, cols, file) => {
    const sql = `SELECT ${cols.join(", ")} FROM ${table} ORDER BY id`;
    const json = execFileSync(process.execPath, [wrangler, "d1", "execute", "nitpicky-feedback", where, "--json", "--command", sql], { encoding: "utf8", maxBuffer: 1 << 30 });
    const rows = JSON.parse(json)[0].results;
    writeFileSync(file, "\uFEFF" + [cols.join(","), ...rows.map((r) => cols.map((c) => cell(r[c])).join(","))].join("\r\n") + "\r\n", "utf8");
    console.log(`${rows.length} ${table} written to ${file}`);
  };
  write("reports", ["id", "at", "sentence", "original", "suggestion", "outcome", "edited", "rule", "model", "source", "version"], out);
  write("problems", ["id", "at", "problem", "model", "source", "version"], out.replace(/(\.csv)?$/, "-problems.csv"));
}
