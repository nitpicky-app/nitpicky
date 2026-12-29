// demo.html?rulesync: a stand-in for chrome.storage.local and its change events, in place before the content script, so a setting
// (the writer's rule overrides) can change while the page runs, as in the extension. selftest.js drives it through __nitpickyStorage.
(() => {
  const store = { engine: "none" }, listeners = [];
  const pick = (keys) => (Array.isArray(keys) ? Object.fromEntries(keys.filter((k) => k in store).map((k) => [k, store[k]])) : { ...keys, ...store });
  globalThis.chrome = { storage: {
    local: { get: (keys, done) => setTimeout(() => done(pick(keys))) },
    onChanged: { addListener: (f) => listeners.push(f) },
  } };
  globalThis.__nitpickyStorage = { set(values) {
    const changes = Object.fromEntries(Object.keys(values).map((k) => [k, { oldValue: store[k], newValue: values[k] }]));
    Object.assign(store, values);
    for (const f of listeners) f(changes, "local");
  } };
})();
