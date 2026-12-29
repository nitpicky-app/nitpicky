// What a report may hold (the Worker, src/worker.js, refuses anything else) and how many a sender may send an hour.
// Two kinds: a suggestion (shared as it is accepted or rejected, or reported by hand) and a problem the writer typed.
// Its own module: the Workers runtime allows only handlers as the main module's exports.

export const LIMIT = 200; // reports per sender per hour: far more than a writer makes, few enough to stop a flood
export const MAX_BODY = 8192; // characters of JSON: a suggestion is well under 2,000, a problem at most 2,000 of text

const text = (max, re) => (v) => typeof v === "string" && v.length > 0 && v.length <= max && (!re || re.test(v));
const FIELDS = {
  sentence: text(1000),
  original: (v) => typeof v === "string" && v.length <= 300, // empty: only in a reported insertion
  suggestion: (v) => typeof v === "string" && v.length <= 300, // empty: a suggestion to delete the words
  outcome: (v) => v === "accepted" || v === "rejected" || v === "edited" || v === "reported",
  edited: text(300),
  rule: text(40, /^[a-z0-9_-]+$/),
  model: text(40, /^[a-z0-9._-]+$/),
  source: (v) => v === "extension" || v === "desktop",
  version: text(20, /^\d+\.\d+\.\d+$/),
};
const OPTIONAL = new Set(["edited", "rule"]);
const PROBLEM = { problem: text(2000), model: FIELDS.model, source: FIELDS.source, version: FIELDS.version };

const fits = (r, fields) =>
  Boolean(r) && typeof r === "object" && !Array.isArray(r) && Object.keys(r).every((key) => Object.hasOwn(fields, key)) &&
  Object.entries(fields).every(([key, ok]) => (r[key] === undefined && OPTIONAL.has(key)) || ok(r[key]));

/** The suggestion report if it is one the app could have sent, else null. */
export function check(r) {
  if (!fits(r, FIELDS)) return null;
  const reported = r.outcome === "reported";
  if (r.original === "" && !reported) return null;
  // The typed text comes with an edit, and may come with a report ("What should it say?"); with nothing else.
  if (r.outcome === "edited" ? r.edited === undefined : r.edited !== undefined && !reported) return null;
  return r;
}

/** The problem report if it is one the app could have sent, else null. */
export const checkProblem = (r) => (fits(r, PROBLEM) ? r : null);

/** Who counts as one sender: an IPv4 address, or an IPv6 network's /64 (one home or phone has the whole range, so each address in it is no new sender). */
export function senderKey(ip) {
  const v4 = /^::ffff:(\d+\.\d+\.\d+\.\d+)$/i.exec(ip);
  if (v4) return v4[1];
  if (!ip.includes(":")) return ip;
  const [a, b] = ip.split("::");
  const head = a ? a.split(":") : [], tail = b ? b.split(":") : [];
  const groups = ip.includes("::") ? [...head, ...Array(Math.max(0, 8 - head.length - tail.length)).fill("0"), ...tail] : head;
  return groups.slice(0, 4).map((g) => (parseInt(g, 16) || 0).toString(16)).join(":");
}
