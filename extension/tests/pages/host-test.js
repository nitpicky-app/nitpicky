// Checks that a host page's own address options never reach the content script (content.js demoQuery wiring).
// Page test: hostpage.html?wordcount&theme=dark. The same options on demo.html are honoured (selftest.js).
(async () => {
  const results = [];
  const check = (name, ok, detail = "") => results.push(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` ${detail}`}`);
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const ui = document.getElementById("nitpicky-root").shadowRoot;
  const $ = (selector) => ui.querySelector(selector);
  const plain = document.getElementById("plain");
  try {
    plain.focus();
    await wait(1500);
    check("the page's query has the demo options", ["wordcount", "theme"].every((k) => new URLSearchParams(location.search).has(k)), location.search);
    check("the checker is on this page", !!$(".pill"));
    check("a host page's ?theme=dark does not choose the theme", !$(".root").classList.contains("dark"));
    check("its ?wordcount does not turn on the word count", !/words/.test($(".pill-text").textContent), $(".pill-text").textContent);
  } catch (error) {
    check("the test ran to the end", false, error.stack);
  }
  const pre = document.createElement("pre");
  pre.id = "results";
  const failed = results.filter((r) => r.startsWith("FAIL")).length;
  pre.textContent = `${results.join("\n")}\nHOSTPAGE ${failed ? "FAILED" : "PASSED"}: ${results.length - failed}/${results.length}`;
  document.body.append(pre);
})();
