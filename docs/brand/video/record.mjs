// Records the real extension and the Windows app's real pages for the video, into public/footage/.
//   node record.mjs <chrome-headless-shell.exe> [scene ...]
// To make the video from nothing: build the extension's test build and the app's pages, `npm install` and `npx remotion browser ensure` here,
// run this with the browser that put in node_modules/.remotion, then `npm run render`, and `npm run gif` for the README's GIF. After a change to texts.json, run answers.mjs first.
import fs from "node:fs";
import path from "node:path";
import { open } from "./capture.mjs";

const here = import.meta.dirname, root = process.env.NITPICKY_ROOT ?? path.join(here, "../../.."), [shell, ...only] = process.argv.slice(2);
const EXTENSION = process.env.NITPICKY_EXTENSION ?? path.join(root, "extension/.output/chrome-mv3-test"), DESKTOP = process.env.NITPICKY_DESKTOP ?? path.join(root, "desktop/app/dist");
const TEXTS = JSON.parse(fs.readFileSync(path.join(here, "texts.json"), "utf8")), ANSWERS = JSON.parse(fs.readFileSync(path.join(here, "answers.json"), "utf8"));
const out = path.join(here, "public/footage");
fs.mkdirSync(out, { recursive: true });
for (const f of ["fonts/besley-latin.woff2", "fonts/atkinson-hyperlegible-next-latin.woff2", "wordmark.svg", "icons/windows.svg", "icons/google-chrome.svg", "icons/microsoft-edge.svg"]) fs.copyFileSync(path.join(root, "website", f), path.join(here, "public", path.basename(f)));
const wanted = (name) => !only.length || only.includes(name);
const UI = `document.getElementById("nitpicky-root").shadowRoot`, BOX = `document.getElementById("box")`;

const find = (at) => ({ "/stage.html": path.join(here, "stage.html"), "/icon.svg": path.join(root, "website/icons/google-chrome.svg"), "/besley-latin.woff2": path.join(root, "website/fonts/besley-latin.woff2") })[at] ?? path.join(EXTENSION, at);
const WIDTH = 896;
async function extension({ width = WIDTH, page = "", words = {}, mic = false } = {}) {
  const s = await open({ shell, out, width, find, url: `/stage.html${mic ? "?mic" : ""}` });
  await s.ev(`(() => {
    document.body.className = ${JSON.stringify(page)};
    const answers = ${JSON.stringify(ANSWERS)};
    NitpickyEngine.check = (text) => structuredClone(answers[text.replaceAll("\u00a0", " ")] ?? []);
    NitpickyEngine.status = () => null;
    globalThis.words = ${JSON.stringify(words)};
    globalThis.middle = (e) => { const r = e.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; };
    // where a piece of the text box's text is, measured on a copy of it
    globalThis.spot = (words, end) => {
      const box = ${BOX}, copy = document.createElement("div"), style = getComputedStyle(box), at = box.value.indexOf(words), r = box.getBoundingClientRect();
      for (const k of ["font", "letterSpacing", "padding", "width", "boxSizing", "whiteSpace"]) copy.style[k] = style[k];
      copy.style.cssText += ";position:fixed;white-space:pre-wrap;overflow-wrap:break-word;visibility:hidden;left:" + r.x + "px;top:" + r.y + "px";
      copy.textContent = box.value; document.body.append(copy);
      const range = document.createRange(); range.setStart(copy.firstChild, at); range.setEnd(copy.firstChild, at + words.length);
      const list = [...range.getClientRects()], q = end ? list.at(-1) : list[0]; copy.remove();
      return end ? [q.right, q.y + q.height / 2] : [q.x, q.y + q.height / 2, q.width];
    };
  })()`);
  return Object.assign(s, {
    fill: (text) => s.ev(`(() => { const b = ${BOX}; b.focus(); b.value = ${JSON.stringify(text)}; b.setSelectionRange(b.value.length, b.value.length); b.dispatchEvent(new Event("input", { bubbles: true })); })()`),
    word: async (w) => { const [x, y, width] = await s.ev(`spot(${JSON.stringify(w)})`); return [x + width * 0.55, y + 3]; },
    button: async (q, [dx, dy] = [0, 0]) => { const [x, y] = await s.waitFor(`(() => { const e = ${UI}.querySelector(${JSON.stringify(q)}); return e && !e.closest("[hidden]") && e.getBoundingClientRect().width ? middle(e) : null; })()`); return [x + dx, y + dy]; },
  });
}

if (wanted("headline")) {
  const s = await extension({ width: 768, page: "headline" });
  await s.fill(TEXTS.headline.replace("checker that leaves", "checker\u00a0that\u00a0leaves"));  // three lines with the mistake first in the last, so its card opens under the text and clear of the pill
  s.place(500, 280);
  await s.seconds(2);
  await s.start("headline");
  await s.seconds(0.8);
  await s.click(await s.word("you're"), { rest: 0.1 });
  s.mark("card");
  await s.seconds(1.0);
  await s.click(await s.button('.fix-card [data-action="accept"]', [6, 2]));
  s.mark("fixed");
  await s.seconds(0.5);
  await s.glide(565, 288);
  await s.seconds(2);
  await s.stop(); await s.close();
}

if (wanted("fixes")) {
  const s = await extension();
  await s.fill("");
  s.place(660, 350);
  await s.seconds(1.5);
  await s.start("fixes");
  await s.seconds(0.4);
  await s.type(TEXTS.shelves, 1);
  s.mark("typed");
  await s.seconds(0.8);
  await s.click(await s.word("finaly"));
  s.mark("card");
  const drift = [[-7, 3], [5, -2], [-3, 2], [9, 1]];
  for (let i = 0; i < 4; i++) {
    await s.seconds([1.1, 0.5, 0.45, 0.4][i]);
    await s.click(await s.button('.fix-card [data-action="accept"]', drift[i]), { rest: 0.06, speed: 1.25 });
  }
  s.mark("fixed");
  await s.seconds(0.4);
  await s.glide(600, 300);
  await s.seconds(1.5);
  await s.stop(); await s.close();
}

if (wanted("word")) {
  // The real dictionary entries, fetched once as the extension fetches them.
  const saved = path.join(here, "words.json"), words = fs.existsSync(saved) ? JSON.parse(fs.readFileSync(saved, "utf8")) : {};
  for (const w of ["pricey", "expensive"].filter((w) => !words[w])) {
    const get = async (url) => (await fetch(url)).json();
    words[w] = { definitions: await get(`https://en.wiktionary.org/api/rest_v1/page/definition/${w}`),
      wikitext: (await get(`https://en.wiktionary.org/w/api.php?action=parse&page=${w}&prop=wikitext&format=json&formatversion=2&redirects=1&origin=*`)).parse.wikitext };
    fs.writeFileSync(saved, JSON.stringify(words));
  }
  const s = await extension({ words });
  await s.ev(`globalThis.wordTable = { ...${fs.readFileSync(path.join(EXTENSION, "word-list.json"), "utf8")}, labels: ${fs.readFileSync(path.join(EXTENSION, "word-labels.json"), "utf8")} }; 0`);
  await s.fill(TEXTS.tickets);
  s.place(640, 330);
  await s.seconds(2);
  await s.start("word");
  await s.seconds(0.3);
  await s.doubleClick(await s.word("pricey"));
  s.mark("card");
  await s.seconds(1.2);
  await s.click(await s.button('.word-chip[data-word="expensive"]'));
  s.mark("meaning");
  await s.seconds(0.8);
  await s.click(await s.button(".word-replace", [-12, 2]));
  s.mark("replaced");
  await s.seconds(0.4);
  await s.glide(610, 320);
  await s.seconds(1.5);
  await s.stop(); await s.close();
}

if (wanted("rewrite")) {
  const { result, progress, seconds, original } = JSON.parse(fs.readFileSync(path.join(here, "rewrite.json"), "utf8")), QUICK = 11;  // shown this many times faster; the video says so
  const s = await extension();
  await s.ev(`NitpickyTools.rewriteWithModel = (text, stopped, count, { onPart, onShare }) => new Promise((done) => {
    if (text !== ${JSON.stringify(original)}) throw new Error("not the recorded text");
    onPart({ part: 1, parts: 1, share: 0, length: text.length, soFar: { text }, rest: text });
    for (const [at, share] of ${JSON.stringify(progress)}) setTimeout(() => onShare(share), at * 1000 / ${QUICK});
    setTimeout(() => done(${JSON.stringify(result)}), ${seconds} * 1000 / ${QUICK});
  }); 0`);
  await s.fill(original);
  s.place(660, 350);
  await s.seconds(1.5);
  await s.start("rewrite");
  await s.seconds(0.3);
  const [x, y] = await s.ev(`spot(${JSON.stringify(original)})`), [x2, y2] = await s.ev(`spot(${JSON.stringify(original)}, true)`);
  await s.glide(x + 1, y, 1.4);
  await s.seconds(0.06);
  await s.press();
  await s.glide(x2 + 6, y2 + 3, 1.3);
  await s.release();
  await s.seconds(0.25);
  await s.click(await s.button(".rewrite-button"), { rest: 0.12 });
  s.mark("working");
  await s.seconds(0.2);
  await s.glide(430, 330);
  await s.waitFor(`!!${UI}.querySelector('.rewrite-card [data-action="replace"]')`);
  s.mark("ready");
  await s.seconds(1.9);
  await s.click(await s.button('.rewrite-card [data-action="replace"]', [5, 1]));
  s.mark("replaced");
  await s.seconds(0.3);
  await s.glide(640, 372);
  await s.seconds(1.6);
  await s.stop(); await s.close();
}

if (wanted("dictation")) {
  // A real dictation from the website: the sound's loudness, the words heard with their times, and what was typed.
  const said = JSON.parse(fs.readFileSync(path.join(root, "website/dictation.json"), "utf8"))[1];
  const s = await extension({ mic: true, width: 640 });  // narrower, so the words in the bar are large enough to read
  await s.fill("");
  s.place(400, 236);
  await s.seconds(1.5);
  await s.start("dictation");
  await s.seconds(0.35);
  await s.click(await s.button(".mic-button"));
  s.mark("listening");
  const say = (e) => s.ev(`(() => { const D = globalThis.__nitpickyDictation; D.event({ id: D.state()?.id, ...${JSON.stringify(e)} }); })()`);
  await s.step(20);
  for (let t = 0; t < said.seconds; t += 0.05) {
    const heard = said.words.filter((w) => w[2] < t - 0.15).map((w) => w[0]), sure = Math.max(0, heard.length - 2);
    await say({ state: "listening", level: (said.peaks[Math.floor(t * 40)] ?? 0) / 100, seconds: t, ...(heard.length ? { settled: heard.slice(0, sure).join(" "), guessing: heard.slice(sure).join(" ") } : {}) });
    await s.step(3);
    if (Math.abs(t - 0.6) < 0.01) await s.glide(372, 214, 0.8);
  }
  await say({ state: "writing" });
  await s.seconds(0.45);
  await say({ state: "result", text: said.typed, level: "b" });
  s.mark("typed");
  await s.seconds(1.3);
  s.mark("read");
  const [x, y] = await s.ev(`spot(${JSON.stringify(said.typed)})`), [x2, y2] = await s.ev(`spot(${JSON.stringify(said.typed)}, true)`);
  await s.glide(x + 1, y, 1.2);
  await s.press();
  await s.glide(x2 + 5, y2 + 3, 1.2);
  await s.release();
  await s.seconds(0.2);
  await s.click(await s.button(".read-button"), { rest: 0.12 });
  await s.ev(`globalThis.__nitpickyHandle({ type: "nitpicky-voice-state", state: "loading" }); 0`);
  await s.seconds(0.35);
  await s.ev(`globalThis.__nitpickyHandle({ type: "nitpicky-voice-state", state: "speaking" }); 0`);
  s.mark("speaking");
  await s.seconds(0.3);
  await s.glide(400, 214);
  await s.seconds(2.4);
  await s.stop(); await s.close();
}

if (wanted("desktop")) {
  // The Windows app's own windows (its built pages), each in a frame where the app would put it, over a drawn Notepad. Tauri is a stand-in.
  const tauri = `<script>(() => {
    let n = 0; const calls = {}, heard = [];
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: "w" }, currentWebview: { label: "w", windowLabel: "w" } },
      transformCallback: (f) => { calls[++n] = f; return n; }, unregisterCallback: (id) => delete calls[id],
      invoke: async (cmd, args) => {
        if (cmd === "plugin:event|listen") { heard.push([args.event, args.handler]); return heard.length; }
        if (cmd === "plugin:event|emit") return emit(args.event, args.payload);
        if (cmd.startsWith("plugin:")) return null;
        if (cmd === "get_theme") return { floating: "light", page: "light" };
        return parent.asked(cmd, args) ?? null;
      } };
    const emit = window.tell = (event, payload) => heard.forEach(([name, id]) => name === event && calls[id]?.({ event, id, payload }));
  })();</script>`;
  const s = await open({ shell, out, width: WIDTH, url: "/desk.html", find: (at) => at === "/desk.html" ? path.join(here, "desk.html") : at.startsWith("/app/") && at.endsWith(".html")
    ? { html: fs.readFileSync(path.join(DESKTOP, at.slice(5)), "utf8").replace("<head>", "<head>" + tauri + (at === "/app/overlay.html" ? "" : "<style>*{box-shadow:none!important}</style>")) } : path.join(DESKTOP, at.slice(5)) });
  const middle = async (q, w, [dx, dy] = [0, 0]) => { const [x, y] = await s.waitFor(`at(${JSON.stringify(q)}, ${JSON.stringify(w)})`); return [x + dx, y + dy]; };
  await s.ev(`globalThis.answers = ${JSON.stringify(ANSWERS)}; put(${JSON.stringify(TEXTS.plants)}); place()`);
  s.place(660, 380);
  await s.seconds(1.2);
  await s.start("desktop");
  await s.seconds(0.5);
  await s.ev("check()");
  s.mark("checked");
  await s.seconds(1.0);
  await s.click(await middle("word", "it's", [2, 2]));
  await s.seconds(1.0);
  await s.click(await middle("card", '[data-button="accept"] button', [7, 2]), { rest: 0.1 });
  await s.seconds(0.8);
  s.mark("offline");
  await s.ev(`document.getElementById("wifi").classList.add("shown")`);
  await s.seconds(0.2);
  await s.click(await middle("page", "#wifi"));
  s.mark("off");
  await s.seconds(0.9);
  await s.click(await middle("page", "#end", [430, 6]), { rest: 0.05 });
  s.mark("typing");
  for (const c of TEXTS.plantsOffline.slice((await s.ev("text")).length)) { await s.ev(`put(text + ${JSON.stringify(c)}, true)`); await s.step(c === " " ? 3 : 2); }
  s.mark("written");
  await s.seconds(0.4);
  await s.ev("check()");
  await s.seconds(0.6);
  await s.click(await middle("word", "sunday", [2, 2]));
  await s.seconds(0.8);
  await s.click(await middle("card", '[data-button="accept"] button', [4, -1]), { rest: 0.1 });
  s.mark("fixed");
  await s.seconds(0.4);
  await s.glide(560, 400);
  await s.seconds(1.6);
  await s.stop(); await s.close();
}
