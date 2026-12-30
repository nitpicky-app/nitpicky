// Firefox only (wxt.config.ts puts it first in every page, content script and the background page, and leaves it out of the Chrome build).
// Firefox's chrome.* takes callbacks and has no offscreen pages; everything else here is written for Chrome's, which gives promises.
{
  const { browser, document, location } = globalThis;
  // Firefox refuses every recording asked for by the background page or a frame in it, where dictation.js records, whatever the writer has allowed. So dictation is
  // off (dictation-route.js) and isn't offered (setup, the popup) until it records somewhere else.
  globalThis.NitpickyNoDictation = true;
  // The rewriter needs threads (cross-origin isolation), which Firefox gives no extension page. There it runs in the desktop app or the writer's own llama-server.
  globalThis.NitpickyNoRewriter = true;
  // "Share suggestions": Firefox asks the writer itself before an extension sends text from a page (wxt.config.ts declares it as optional). `ask` needs a click.
  const share = "websiteContent";
  globalThis.NitpickyDataConsent = {
    ask: () => browser.permissions.request({ data_collection: [share] }),
    given: async () => Boolean((await browser.permissions.getAll()).data_collection?.includes(share)),
  };
  if (location.pathname !== "/_generated_background_page.html") globalThis.chrome = browser;
  else {
    globalThis.importScripts = () => {};  // the manifest lists them
    // The background page is a real page that stays open, so the offscreen page (the models, the sound) is a frame in it.
    let open = false;
    const offscreen = {
      hasDocument: async () => open,
      createDocument: ({ url }) => new Promise((resolve) => {
        const frame = document.createElement("iframe");
        frame.addEventListener("load", () => { open = true; resolve(); });
        frame.src = browser.runtime.getURL(url);
        document.documentElement.append(frame);
      }),
    };
    globalThis.chrome = Object.create(browser, { offscreen: { value: offscreen } });
  }
}
