// Nitpicky's opt-in feedback service (a Cloudflare Worker with a D1 database, schema.sql).
// POST /report with one JSON report. The apps send one when the user has turned sharing on and accepts or rejects a suggestion, and when
// the user presses Send on a report of their own: a wrong suggestion, or a problem.
// Every field is checked against what the app sends, so junk is refused before it is stored. The sender's address is never stored:
// only a hash of it (an IPv6 address by its /64), salted with a secret (SALT) and the day, counts reports per hour (LIMIT), and the counts are dropped after a day
// (the clean-up runs every hour, so none is kept past about 25 hours).

import { LIMIT, MAX_BODY, check, checkProblem, senderKey } from "./report.js";
import "../../extension/public/feedback.js"; // the apps' masking (globalThis.NitpickyFeedback), applied again here so a later fix also covers older apps

// The report with emails, links, @handles and numbers masked, checked again (a masked number is longer), or null.
function masked(r) {
  const { mask } = globalThis.NitpickyFeedback;
  if ("problem" in r) return checkProblem({ ...r, problem: mask(r.problem) });
  const out = { ...r, sentence: mask(r.sentence), original: mask(r.original), suggestion: mask(r.suggestion) };
  if (r.edited !== undefined) out.edited = mask(r.edited);
  return check(out);
}

const CORS = { "access-control-allow-origin": "*", "access-control-allow-methods": "POST, OPTIONS", "access-control-allow-headers": "content-type", "access-control-max-age": "86400" };
const reply = (status, body = null) => new Response(body, { status, headers: CORS });

async function senderHash(ip, salt, day) {
  const bytes = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(`${salt}|${day}|${ip}`));
  return [...new Uint8Array(bytes)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname !== "/report") return reply(404);
    if (request.method === "OPTIONS") return reply(204);
    if (request.method !== "POST") return reply(405);
    if (!env.SALT) return reply(500, "not configured");

    // Its declared length first: a body that says it is too large is never read. (One that doesn't say, or lies, is still counted once read.)
    if (Number(request.headers.get("content-length")) > MAX_BODY) return reply(400);
    const raw = await request.text();
    if (raw.length > MAX_BODY) return reply(400);
    let report;
    try {
      const parsed = JSON.parse(raw);
      report = ("problem" in parsed ? checkProblem(parsed) : check(parsed)) && masked(parsed);
    } catch {
      report = null;
    }
    if (!report) return reply(400);

    const hour = Math.floor(Date.now() / 3_600_000);
    const hash = await senderHash(senderKey(request.headers.get("cf-connecting-ip") ?? ""), env.SALT, Math.floor(hour / 24));
    const count = await env.DB.prepare(
      "INSERT INTO senders (hash, hour, n) VALUES (?, ?, 1) ON CONFLICT (hash, hour) DO UPDATE SET n = n + 1 RETURNING n",
    ).bind(hash, hour).first();
    if (count.n > LIMIT) return reply(429);

    const at = new Date().toISOString();
    if ("problem" in report) {
      await env.DB.prepare("INSERT INTO problems (at, problem, model, source, version) VALUES (?, ?, ?, ?, ?)")
        .bind(at, report.problem, report.model, report.source, report.version).run();
    } else {
      await env.DB.prepare(
        "INSERT INTO reports (at, sentence, original, suggestion, outcome, edited, rule, model, source, version) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
      ).bind(at, report.sentence, report.original, report.suggestion, report.outcome, report.edited ?? null,
        report.rule ?? null, report.model, report.source, report.version).run();
    }
    return reply(201);
  },

  // Hourly (wrangler.toml's cron): the hourly counts older than a day go, so a row lives at most about 25 hours.
  async scheduled(_event, env) {
    await env.DB.prepare("DELETE FROM senders WHERE hour < ?").bind(Math.floor(Date.now() / 3_600_000) - 24).run();
  },
};
