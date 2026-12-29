// Page test for the browser speed test (speed-test.js), and the source of the reference machine's browser numbers
// (extension/tests/speed-reference.mjs reads the BENCH line). Open speed-test.html?test.
(async () => {
  const lines = [];
  try {
    const start = performance.now();
    const bench = await globalThis.NitpickySpeed.run();
    const seconds = (performance.now() - start) / 1000;
    lines.push(`${[bench.single, bench.multi, bench.memGbps].every((v) => Number.isFinite(v) && v > 0) ? "PASS" : "FAIL"} the speed test gives three positive scores`);
    // The timed work is 0.3 s plus the copies; most of the rest is starting two WASM runtimes (about 1.7 s each on a busy computer).
    lines.push(`${seconds < 8 ? "PASS" : "FAIL"} and takes under 8 seconds (${seconds.toFixed(2)} s)`);
    lines.push(`BENCH ${JSON.stringify(bench)} threads ${globalThis.NitpickySpeed.modelThreads()}`);
    // The way the extension runs it: in a frame of its own, taken away after, so the page that holds the grammar engine keeps no copy buffers and no extra WASM runtimes.
    const framed = await globalThis.NitpickySpeed.runIsolated();
    lines.push(`${[framed.single, framed.multi, framed.memGbps].every((v) => Number.isFinite(v) && v > 0) ? "PASS" : "FAIL"} the same test in a frame of its own gives three positive scores`);
    lines.push(`${document.querySelector("iframe") ? "FAIL" : "PASS"} and the frame is gone afterwards`);
  } catch (error) {
    lines.push(`FAIL the speed test ran: ${error}`);
  }
  const failed = lines.filter((l) => l.startsWith("FAIL")).length;
  const pre = document.createElement("pre");
  pre.id = "results";
  pre.textContent = `${lines.join("\n")}\nSPEEDTEST ${failed ? "FAILED" : "PASSED"}`;
  document.body.append(pre);
})();
