// The shared troubleshooting page's words (lib/troubleshoot.ts). node --test extension/tests/troubleshoot.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { details, summary } from "../lib/troubleshoot.ts";

const topic = (error = null) => ({ title: "Model server didn't start", error, checks: [{ id: "port", name: "Port 8080 is free" }, { id: "folder", name: "The model folder is there" }] });
const passed = { at: "passed" }, unknown = { at: "unknown" }, failed = { at: "failed", say: "node.exe is using it." };

test("the summary is the first failed check's reason, in the page's order", () => {
  assert.equal(summary(topic("x"), { folder: { at: "failed", say: "It's gone." }, port: failed }), "node.exe is using it.");
});
test("nothing failed: whether it works, or the checks found nothing", () => {
  assert.equal(summary(topic("x"), { port: passed, folder: passed }), "Every check passed, but it still doesn't work.");
  assert.equal(summary(topic(), { port: passed, folder: passed }), "Everything checked here is working.");
  assert.equal(summary(topic(), { port: unknown, folder: passed }), "Nothing wrong was found, but some checks couldn't finish.");
  assert.equal(summary(topic("x"), { port: unknown, folder: passed }), "Some checks couldn't finish, and it still doesn't work.");
});
test("while a check still runs there is no verdict, unless one has failed", () => {
  assert.equal(summary(topic(), { folder: passed }), "Checking…");
  assert.equal(summary(topic(), { port: failed }), "node.exe is using it.");
});
test("the details say the version, the error, every check and the log", () => {
  assert.equal(details("0.1.0", topic("port 8080 is taken"), { port: failed, folder: { at: "passed", log: ["last line"] } }),
    "Nitpicky 0.1.0\nModel server didn't start\nError: port 8080 is taken\nfailed: Port 8080 is free: node.exe is using it.\npassed: The model folder is there\nlog: last line");
  assert.ok(details("0.1.0", topic(), {}).endsWith("not finished: The model folder is there"));
});
