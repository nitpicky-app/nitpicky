// Loads a page's test file when the address ends in ?test, before the page's own (deferred, module) scripts run, so the test's
// stand-ins for Chrome's APIs are in place first. A classic script tag, since extension pages allow no inline script.
// With data-any-search (the demo page), any address with a query loads it: ?test, ?shot=fix, ?prefs&theme=dark and so on.
(() => {
  const hook = document.currentScript;
  // data-search="?x": a hook that loads its file for that address only (a stand-in that must come before the page's own scripts).
  if (hook.dataset.search ? location.search === hook.dataset.search : /^\?test(&(published|fix))?$/.test(location.search) || (hook.dataset.anySearch !== undefined && location.search)) document.write(`<script src="/${hook.dataset.test}"><\/script>`);
})();
