import { test } from "node:test";
import assert from "node:assert/strict";
import { mustStartWithout, normalImports } from "../scripts/imports.mjs";

// node.exe stands in for the app: it needs KERNEL32.dll to start and doesn't need DirectML.dll.
test("an exe that needs a DLL to start is refused, one that doesn't passes", () => {
  assert.ok(normalImports(process.execPath).includes("kernel32.dll"));
  mustStartWithout(process.execPath, ["directml.dll", "d3d12.dll"]);
  assert.throws(() => mustStartWithout(process.execPath, ["kernel32.dll"]), /can't start without kernel32\.dll/);
});
