// demo.html?memory and ?memory&again (and ?feedback): a stand-in for chrome.storage.local that keeps its values in the page's localStorage, so what the writer told the
// app (the dictionary, the dismissals) survives a reload as it does in the extension. ?memory starts clean; ?memory&again is the same page after
// the reload. selftest.js drives it through __nitpickyStorage (a change from outside, as the settings screen's).
(() => {
  const KEY = "nitpicky-memory-test";
  if (["?memory", "?neverbox", "?keys", "?feedback", "?dictation"].includes(location.search)) localStorage.removeItem(KEY);
  const loaded = new Promise((resolve) => (document.readyState === "loading" ? addEventListener("DOMContentLoaded", resolve) : resolve()));  // the page's scripts have all run
  const store = { engine: "none", ...JSON.parse(localStorage.getItem(KEY) || "{}") }, listeners = [];
  const pick = (keys) => (Array.isArray(keys) ? Object.fromEntries(keys.filter((k) => k in store).map((k) => [k, store[k]])) : { ...keys, ...store });
  const put = (values) => {
    const changes = Object.fromEntries(Object.keys(values).map((k) => [k, { oldValue: store[k], newValue: values[k] }]));
    Object.assign(store, values);
    localStorage.setItem(KEY, JSON.stringify(store));
    for (const f of listeners) f(changes, "local");
  };
  // demo.html?feedback: what the page sends to the service worker is kept in __nitpickySent (nothing is sent anywhere).
  const sent = (globalThis.__nitpickySent = []);
  globalThis.chrome = { ...(location.search === "?feedback" ? { runtime: { sendMessage: async (m) => { sent.push(m); } } } : {}), storage: {
    local: { get: (keys, done) => loaded.then(() => setTimeout(() => done(pick(keys)))), set: (values, done) => { put(values); done?.(); } },
    onChanged: { addListener: (f) => listeners.push(f) },
  } };
  globalThis.__nitpickyStorage = { set: put, get: () => ({ ...store }) };
})();
