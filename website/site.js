// The page ships with the right words. This puts the mistakes in where the product is shown (the title and the two windows), marks them,
// and lets the visitor fix them with the product's own card. Every one is a mistake Nitpicky Standard catches, with the reason it gives.
const $ = (s, root = document) => root.querySelector(s), $$ = (s, root = document) => [...root.querySelectorAll(s)];
const calm = matchMedia("(prefers-reduced-motion: reduce)");
const el = (tag, props = {}, ...kids) => { const e = Object.assign(document.createElement(tag), props); e.append(...kids); return e; };
const icon = (d) => `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${d}"/></svg>`;
const ARROW = icon("M5 12h14m-7-7 7 7-7 7"), TICK = icon("M20 6 9 17l-5-5"), CROSS = icon("M18 6 6 18M6 6l12 12");
const say = (text) => { $("#say").textContent = text; };
const glide = "cubic-bezier(.3,.7,.2,1)";
// Runs once, when the first of the elements comes into view.
const onSight = (list, run, options = { threshold: .3 }) => { const io = new IntersectionObserver((seen) => { if (seen.some((s) => s.isIntersecting)) { io.disconnect(); run(); } }, options); [list].flat().forEach((e) => io.observe(e)); };

// A field is a piece of writing with its own marks and card.
function field(root, changed = () => {}) {
  const card = el("div", { className: "card", hidden: true });
  card.dataset.ui = "";
  card.setAttribute("role", "dialog"); card.setAttribute("aria-label", "Suggestion");
  const items = $$("[data-wrong]", root).map((node) => ({ right: node.textContent, wrong: node.dataset.wrong, kind: node.dataset.kind, why: node.dataset.why, node, state: "open" }));
  const total = items.length;
  let current = null;
  const left = () => items.filter((x) => x.state === "open");
  const swap = (x, node) => { x.node.replaceWith(node); x.node = node; };

  function plant(x) {
    const b = el("button", { type: "button", className: "slip", textContent: x.wrong });
    b.setAttribute("aria-haspopup", "dialog"); b.setAttribute("aria-expanded", "false");
    b.onclick = () => current === x ? close(true) : open(x, true);
    swap(x, b); x.state = "open";
  }
  function place(x) {
    const at = x.node.getBoundingClientRect(), box = root.getBoundingClientRect(), title = x.node.closest("h1");
    const edge = title ? title.getBoundingClientRect().left - box.left : 10;  // the page's own margin
    const max = Math.min(box.width, document.documentElement.clientWidth - Math.max(0, box.left)) - card.offsetWidth - edge;
    const size = parseFloat(getComputedStyle(x.node).fontSize);
    // Under the word; on a phone, and in the small windows of a tablet, under the whole paragraph, so the card never covers the words after it.
    const under = innerWidth <= (x.node.closest(".window") ? 1100 : 760) ? x.node.closest("h1, p").getBoundingClientRect().bottom + 8 : at.bottom + size * .1 + 10;
    card.style.left = Math.max(edge, Math.min(at.left - box.left + (title ? size * .19 : 0), max)) + "px";  // in the title, clear of the line that ends beside it
    card.style.top = under - box.top + "px";
  }
  function open(x, focus) {
    if (current?.state === "open") current.node.setAttribute("aria-expanded", "false");
    current = x; x.node.setAttribute("aria-expanded", "true");
    card.innerHTML = `<p class="kind">${x.kind}${total > 1 ? `<b>${items.indexOf(x) + 1} of ${total}</b>` : ""}</p><p class="swap"><del>${x.wrong}</del>${ARROW}<span class="sr">change to</span><ins>${x.right}</ins></p><p class="why">${x.why}</p>
      <div class="acts"><button type="button" class="yes">${TICK}Accept</button><button type="button" class="no">${CROSS}Dismiss</button></div>`;
    $(".yes", card).onclick = () => settle(x, "done", x.right);
    $(".no", card).onclick = () => settle(x, "kept", x.wrong);
    show(x, focus);
  }
  function show(x, focus) {
    card.hidden = false; card.classList.remove("pop"); place(x); void card.offsetWidth; card.classList.add("pop");
    if (focus) $("button", card)?.focus({ preventScroll: true });
  }
  function settle(x, state, word) {
    x.state = state;
    swap(x, el("span", { className: "slip " + state, textContent: word }));
    const rest = left().length, more = rest ? `${["", "One", "Two"][rest]} left in this text.` : "Nothing left to fix.";
    const said = state === "done" ? "Fixed." : "Kept as you wrote it.";
    card.innerHTML = `<p class="said-so">${said}</p><p class="why">${more}</p><div class="acts"></div>`;
    const go = el("button", { type: "button", className: "yes", textContent: rest ? "Next one" : "Start again", onclick: rest ? next : reset });
    $(".acts", card).append(go);
    show(x, true); changed(rest); say(`${said} ${more}`);
  }
  function close(refocus) {
    if (card.hidden) return;
    card.hidden = true;
    if (current?.state === "open") { current.node.setAttribute("aria-expanded", "false"); if (refocus) current.node.focus({ preventScroll: true }); }
    current = null;
  }
  function next() {
    const from = items.indexOf(current), order = [...items.slice(from + 1), ...items.slice(0, from + 1)];
    const x = order.find((y) => y.state === "open");
    x ? open(x, true) : reset();
  }
  function reset() {
    close(); items.forEach(plant); changed(total); open(items[0], true);
  }

  root.append(card); items.forEach(plant); changed(total);
  addEventListener("resize", () => { if (!card.hidden && current) place(current); });
  document.fonts?.ready.then(() => { if (!card.hidden && current) place(current); });
  document.addEventListener("keydown", (e) => { if (e.key === "Escape" && !card.hidden && (card.contains(document.activeElement) || current?.node === document.activeElement)) close(true); });
  return { items, card, open, next, reset, close };
}

/* The title, then the two windows */
const hero = $(".hero");
if (hero) {
  const title = field(hero);
  title.open(title.items[0], false);
  hero.classList.add("draw"); title.card.classList.replace("pop", "first");
  title.card.addEventListener("animationend", () => title.card.classList.remove("first"), { once: true });
  for (const w of $$(".window .field")) {
    const pill = el("button", { type: "button", className: "pill", innerHTML: `<svg class="wordmark" aria-hidden="true"><use href="#wordmark"/></svg><i></i><span></span>` });
    const f = field(w, (left) => {
      $("span", pill).textContent = left || "Nothing to fix"; pill.classList.toggle("clear", !left);
      pill.setAttribute("aria-label", left ? `Nitpicky, ${left} to fix` : "Nitpicky, Nothing to fix");
    });
    w.append(pill); pill.onclick = f.next;
    if (w.closest(".browser")) f.open(f.items.at(-1), false);
  }
}

/* On a phone or tablet there is nothing to install: the page offers to send itself to a computer instead (site.css, .touch) */
document.documentElement.classList.toggle("touch", matchMedia("(hover:none) and (pointer:coarse)").matches);
const send = $(".send button");
if (send) send.onclick = async () => {
  const url = location.origin + location.pathname, says = $(".send [role=status]");
  try { if (navigator.share) await navigator.share({ title: document.title, url }); else { await navigator.clipboard.writeText(url); says.textContent = "Link copied."; } }
  catch (e) { if (e.name !== "AbortError") says.textContent = "Copy this address: " + url; }
};

/* The bar */
const bar = $(".nav"), menu = $(".menu");
const paint = () => bar.classList.toggle("off", !hero || scrollY > hero.offsetHeight - bar.offsetHeight);
addEventListener("scroll", paint, { passive: true }); paint();
const toggle = (on) => { bar.classList.toggle("open", on); menu.setAttribute("aria-expanded", String(on)); menu.textContent = on ? "Close" : "Menu"; $("main").inert = $("footer").inert = on; };
menu.onclick = () => toggle(!bar.classList.contains("open"));
$("#menu").addEventListener("click", (e) => { if (e.target.closest("a")) toggle(false); });
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && bar.classList.contains("open")) { toggle(false); menu.focus(); } });

/* Buttons of which one is pressed: the ground slides to it */
for (const tabs of $$(".tabs")) {
  const slide = () => { const b = $("[aria-pressed=true]", tabs); [["--x", b.offsetLeft], ["--y", b.offsetTop], ["--w", b.offsetWidth], ["--h", b.offsetHeight]].forEach(([k, v]) => tabs.style.setProperty(k, v + "px")); };
  slide(); const watch = new ResizeObserver(slide); [tabs, ...$$("button", tabs)].forEach((e) => watch.observe(e)); requestAnimationFrame(() => tabs.classList.add("slides"));
  tabs.addEventListener("click", (e) => { const b = e.target.closest("button"); if (!b) return; $$("button", tabs).forEach((x) => x.setAttribute("aria-pressed", String(x === b))); slide(); });
}

/* The letters: the marks are written when they come into view, and again for each one picked, with its reasons and its comparison */
const letters = $$(".letter");
if (letters.length) {
  for (const letter of letters) $$(".fix, .stet", letter).forEach((m, i) => m.style.setProperty("--i", i));
  const sets = [letters, $$(".reason"), $$(".same .case")];
  $$(".letters .tabs button").forEach((b, i) => b.addEventListener("click", () => {
    for (const set of sets) set.forEach((s, j) => { s.hidden = i !== j; });
    letters.forEach((s, j) => { s.classList.remove("wait"); s.classList.toggle("mark", i === j); });
  }));
  if (!calm.matches && letters[0].getBoundingClientRect().top > innerHeight) {
    letters[0].classList.add("wait");
    onSight(letters[0], () => { letters[0].classList.remove("wait"); letters[0].classList.add("mark"); });
  }
}

/* What two texts share: for each word of y, its place in x (undefined: new). */
function pairs(x, y) {
  const m = x.length, k = y.length, t = Array.from({ length: m + 1 }, () => new Uint16Array(k + 1)), at = Array(k).fill(undefined);
  for (let i = m; i--;) for (let j = k; j--;) t[i][j] = x[i] === y[j] ? t[i + 1][j + 1] + 1 : Math.max(t[i + 1][j], t[i][j + 1]);
  for (let i = 0, j = 0; i < m && j < k;) if (x[i] === y[j]) at[j++] = i++; else if (t[i + 1][j] >= t[i][j + 1]) i++; else j++;
  return at;
}
const bare = (w) => w.toLowerCase().replace(/[^a-z0-9']/g, "");

/* A rewrite: the words both texts have travel to their new places, the cut ones are crossed out in the text below. The texts are the rewriter's saved answers. */
const passage = $(".passage p");
if (passage) {
  const drafts = $$(".drafts > div").map((d) => $$("p", d).map((p) => p.textContent.split(" "))), versions = $$("#rewrite .tabs button"), cuts = $("#rewrite .cuts"), stage = passage.parentNode;
  let which = 0, version = calm.matches ? 1 : 0, touched = false; // without motion nothing would play the change, so it starts on the rewrite
  // In order first; a word that changed sides of the sentence is still the same word.
  const follow = (x, y) => { const at = pairs(x, y), used = new Set(at); y.forEach((w, j) => { if (at[j] === undefined) { const i = x.findIndex((v, i) => v === w && !used.has(i)); if (i >= 0) { at[j] = i; used.add(i); } } }); return at; };
  const fill = (p, words, made = () => "") => { const list = words.map((w, j) => el("span", { textContent: w, className: made(j) })); p.replaceChildren(...list.flatMap((s, j) => j ? [" ", s] : [s])); return list; };
  function show(moving) {
    const old = $$("span", passage), was = old.map((s) => s.getBoundingClientRect()), home = stage.getBoundingClientRect();
    const [first] = drafts[which], words = drafts[which][version], kept = follow(first.map(bare), words.map(bare)), changed = version > 0;
    const now = fill(passage, words, (j) => kept[j] === undefined ? "new" : "");
    // The text as written, under the rewrite, with the words that went crossed out. It keeps its place when there is nothing to cross out.
    cuts.replaceChildren(...first.flatMap((w, i) => [i ? " " : "", changed && !kept.includes(i) ? el("del", { textContent: w }) : w])); cuts.style.visibility = changed ? "" : "hidden";
    versions.forEach((b, j) => { $("b", b).textContent = `${drafts[which][j].length} words`; b.setAttribute("aria-pressed", String(j === version)); });
    $$(".ghost", stage).forEach((g) => g.remove());
    if (calm.matches || !old.length) return;
    if (changed) cuts.animate([{ opacity: 0 }, {}], { duration: 300, delay: moving ? 300 : 0, easing: glide, fill: "backwards" });
    if (!moving) return now.forEach((s, j) => s.animate([{ opacity: 0, transform: "translateY(.3em)" }, {}], { duration: 260, delay: j * 9, easing: glide, fill: "backwards" }));
    const from = follow(old.map((s) => bare(s.textContent)), now.map((s) => bare(s.textContent))), places = now.map((s) => s.getBoundingClientRect());
    now.forEach((s, j) => {
      const a = was[from[j]], b = places[j];
      if (a) s.animate([{ transformOrigin: "0 0", transform: `translate(${a.left - b.left}px,${a.top - b.top}px) scale(${a.height / b.height})` }, { transformOrigin: "0 0", transform: "none" }], { duration: 680, easing: glide });
      else s.animate([{ opacity: 0, transform: "translateY(.4em)" }, {}], { duration: 300, delay: 300, easing: glide, fill: "backwards" });
    });
    old.forEach((s, i) => {
      if (from.includes(i)) return;
      const ghost = el("span", { className: "ghost", textContent: s.textContent, ariaHidden: "true" });
      Object.assign(ghost.style, { left: was[i].left - home.left + "px", top: was[i].top - home.top + "px" });
      stage.append(ghost);
      ghost.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 260, easing: "ease-in", fill: "forwards" }).onfinish = () => ghost.remove();
    });
  }
  passage.replaceChildren(); show();
  versions.forEach((b, j) => b.addEventListener("click", () => { touched = true; if (j === version) return; version = j; show(true); }));
  $("#rewrite .another").onclick = () => { touched = true; which = (which + 1) % drafts.length; show(false); };
  if (!calm.matches) onSight(passage, () => setTimeout(() => { if (!touched) versions[1].click(); }, 1000), { threshold: .9 });
}

// A canvas the size it is shown at; colours come from its own text colour.
function sheet(canvas) {
  const dpr = devicePixelRatio || 1, w = canvas.clientWidth, h = canvas.clientHeight, ctx = canvas.getContext("2d");
  if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) { canvas.width = Math.round(w * dpr); canvas.height = Math.round(h * dpr); }
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0); ctx.clearRect(0, 0, w, h);
  return { ctx, w, h };
}
// A message as bars: `look(seconds)` gives each bar's strength, its share of its height, and whether it was cut.
function bars(canvas, { peaks, seconds }, pitch, look) {
  const { ctx, w, h } = sheet(canvas), n = Math.floor(w / pitch), css = getComputedStyle(canvas), wide = Math.max(1.5, pitch * .55);
  for (let i = 0; i < n; i++) {
    const a = Math.floor(i / n * peaks.length), b = Math.max(a + 1, Math.floor((i + 1) / n * peaks.length)), [alpha, share, cut] = look((i + .5) / n * seconds);
    const tall = Math.max(wide, Math.max(...peaks.slice(a, b)) / 99 * h * share);
    ctx.globalAlpha = alpha; ctx.fillStyle = cut ? css.getPropertyValue("--error") : css.color;
    ctx.beginPath(); ctx.roundRect(i * pitch, (h - tall) / 2, wide, tall, wide / 2); ctx.fill();
  }
}

/* A dictated message: the sound drawn, the words said under it, and what the engine typed. It is silent. */
const talk = $("#talk");
if (talk) onSight(talk, async () => {
  const said = await (await fetch("dictation.json")).json();
  const canvas = $("#wave"), heard = $(".heard"), typed = $(".typed");
  let which = 0, words = [], out = [], clock = Infinity, frame;
  const missed = [, , " It missed the correction: the twelfth should have gone."];
  function load() {
    const { words: list, typed: text } = said[which], at = pairs(list.map(([w]) => bare(w)), text.split(/\s+/).map(bare));
    words = list.map(([w, from, to, cut]) => ({ from, to, cut, node: el("span", { textContent: w, className: cut ? "cut" : "" }) }));
    heard.replaceChildren(...words.flatMap((w, i) => i ? [" ", w.node] : [w.node]));
    let j = 0; out = [];
    typed.replaceChildren(...text.split("\n").filter(Boolean).map((line) => el("span", { className: "line" }, ...line.split(" ").flatMap((w, i) => { const node = el("span", { className: "word", textContent: w }); out.push({ node, from: words[at[j++]]?.from ?? 0 }); return i ? [" ", node] : [node]; }))));
    $("#talk .note").textContent = `This is what the app typed, word for word.${missed[which] ?? ""}`;
    lay();
  }
  // Each word sits under its own sound, as far as the words before it leave room; on a narrow screen they run on as a paragraph.
  function lay() {
    heard.classList.remove("timed");
    const wide = canvas.clientWidth, gap = 7, widths = words.map((w) => w.node.offsetWidth), scale = wide / said[which].seconds;
    if (widths.reduce((s, w) => s + w + gap, 0) < wide) {
      heard.classList.add("timed");
      const x = []; let free = 0;
      words.forEach((w, i) => { x[i] = Math.max(free, w.from * scale); free = x[i] + widths[i] + gap; });
      let limit = wide;
      for (let i = words.length; i--;) { x[i] = Math.min(x[i], limit - widths[i]); limit = x[i] - gap; words[i].node.style.left = x[i] + "px"; }
    }
    draw();
  }
  function draw() {
    const { seconds } = said[which];
    bars(canvas, said[which], canvas.clientWidth < 520 ? 4 : 6, (t) => {
      const cut = words.find((w, i) => w.cut && t >= (words[i - 1]?.to ?? 0) && t <= (words[i + 1]?.from ?? w.to)), gone = cut ? Math.min(1, Math.max(0, (clock - cut.to) / .3)) : 0;
      return [t > clock ? .22 : 1, 1 - gone * .62, cut && clock > t];
    });
    words.forEach((w) => { w.node.classList.toggle("ahead", w.from > clock); w.node.classList.toggle("struck", !!w.cut && clock >= w.to); });
    out.forEach((w) => w.node.classList.toggle("on", w.from <= clock));
    canvas.dataset.clock = Math.min(clock, seconds);
  }
  const rest = () => { cancelAnimationFrame(frame); clock = Infinity; draw(); };
  // The message is said and typed at two and a half times its speed.
  function sweep() {
    cancelAnimationFrame(frame);
    if (calm.matches) return rest();
    const start = performance.now(), end = said[which].seconds + .5;
    const step = (t) => { clock = (t - start) / 1000 * 2.5; if (clock > end) return rest(); draw(); frame = requestAnimationFrame(step); };
    clock = 0; draw(); frame = requestAnimationFrame(step);
  }
  $("#talk .another").onclick = () => { which = (which + 1) % said.length; load(); sweep(); };
  if (!calm.matches) clock = 0;  // empty until it is seen
  load(); new ResizeObserver(lay).observe(canvas); document.fonts?.ready.then(lay);
  onSight(canvas, sweep, { threshold: .6 });
  canvas.dataset.ready = "";
}, { rootMargin: "400px" });

/* The smaller things: one example each, put back to its start whenever it is chosen */
const small = $("#small");
if (small) {
  const scenes = $$(".scene", small), fresh = scenes.map((s) => s.innerHTML);
  const put = (node, text, state = "done") => node.replaceWith(el("span", { className: "slip " + state, textContent: text }));
  const open = (card) => { card.hidden = false; card.classList.remove("pop"); void card.offsetWidth; card.classList.add("pop"); $("button", card).focus({ preventScroll: true }); };
  const answer = (scene, said, more = "") => {
    const card = $(".card:not([hidden])", scene);
    card.innerHTML = `<p class="said-so">${said}</p>${more ? `<p class="why">${more}</p>` : ""}<div class="acts"><button type="button" class="yes" data-act="again">Start again</button></div>`;
    open(card); say(`${said} ${more}`);
  };
  const choose = (i) => { scenes[i].innerHTML = fresh[i]; scenes[i].style.minHeight = ""; scenes.forEach((s, j) => { s.inert = i !== j; }); };
  const acts = {
    swap: (scene, b) => { put($(".picked", scene), b.textContent); answer(scene, "Swapped in."); },
    cite: (scene) => { $(".cite", scene).before(" "); put($(".cite", scene), "(Brysbaert, 2019)"); answer(scene, "Citation added.", "The full reference goes at the end of your text."); },
    show: (scene) => { $(".doubt", scene).classList.add("on"); $(".ask", scene).hidden = true; open($(".maybe", scene)); },
    yes: (scene) => { const m = $("[data-fix]", scene); put(m, m.dataset.fix); answer(scene, "Fixed."); },
    no: (scene) => { const m = $("[data-fix]", scene); put(m, m.textContent, "kept"); answer(scene, "Kept as you wrote it."); },
    rule: (scene, b) => { const on = b.getAttribute("aria-checked") !== "true"; b.setAttribute("aria-checked", on); $(`[data-mark=${b.dataset.rule}]`, scene).classList.toggle("wave", on); },
    again: (scene) => { choose(scenes.indexOf(scene)); $("button", scene).focus({ preventScroll: true }); },
  };
  $$(".picks button", small).forEach((b, i) => b.addEventListener("click", () => choose(i)));
  small.addEventListener("click", (e) => { const b = e.target.closest("[data-act]"); const scene = b?.closest(".scene"); if (!scene) return; scene.style.minHeight = scene.offsetHeight + "px"; acts[b.dataset.act](scene, b); });  // a shorter answer never shrinks the page
}

for (const row of $$(".sizes tbody tr")) $$("td", row).forEach((td, i) => td.dataset.label = $$(".sizes thead th")[i + 1].textContent);

/* Five hundred sentences drawn as a page of print: one bar a word, red where the chosen model changed the sentence. */
const canvas = $("#page");
if (canvas) {
  const quote = $(".quote .line"), from = $(".quote .from span"), who = $$(".who button");
  let data, model = "standard", boxes = [], sweep = 1, chosen = 22, frame;
  const changed = () => data.changed[model];

  // The words flow into two columns; the scale is the largest at which all of them fit.
  function layout() {
    const w = canvas.clientWidth, h = canvas.clientHeight, columns = w < 520 ? 1 : 2, gutter = 28, col = (w - gutter * (columns - 1)) / columns;
    const flow = (unit) => {
      const pitch = unit * 4.4, out = []; let x = 0, y = 0, c = 0;
      data.sentences.forEach(([, text, length], n) => {
        for (const word of (text ?? "x".repeat(length)).split(" ")) {
          const width = word.length * unit;
          if (x + width > col) { x = 0; y += pitch; if (y + pitch > h) { y = 0; c++; } }
          out.push([n, c * (col + gutter) + x, y, width, pitch]); x += width + unit * 1.3;
        }
      });
      return c < columns ? out : null;
    };
    let low = .3, high = 6;
    for (let i = 0; i < 22; i++) { const mid = (low + high) / 2; if (flow(mid)) low = mid; else high = mid; }
    boxes = flow(low);
  }
  function draw() {
    const { ctx } = sheet(canvas), list = changed(), read = sweep * boxes.length;
    boxes.forEach(([n, x, y, width, pitch], i) => {
      const tall = Math.max(1.6, pitch * .5), on = n === chosen;
      if (on) { ctx.fillStyle = "#b9d9e0"; ctx.fillRect(x - 3, y - 1.5, width + 6, pitch + 3); }
      ctx.fillStyle = i > read ? "rgba(244,239,229,.14)" : list[n] !== undefined ? (on ? "#c8384a" : "#e8687a") : on ? "#1b1a17" : "rgba(244,239,229,.42)";
      ctx.fillRect(x, y + (pitch - tall) / 2, width, tall);
    });
  }
  function read() {
    cancelAnimationFrame(frame);
    if (calm.matches) { sweep = 1; return draw(); }
    const start = performance.now();
    const step = (t) => { sweep = Math.min(1, (t - start) / 1500); draw(); if (sweep < 1) frame = requestAnimationFrame(step); };
    frame = requestAnimationFrame(step);
  }
  // The words that differ, struck out and written in: what both ends share is left as it is.
  function diff(a, b) {
    const x = a.split(" "), y = b.split(" "), at = pairs(x, y), out = []; let i = 0;
    const put = (tag, word) => { const last = out.at(-1); if (last && last[0] === tag) last[1] += " " + word; else out.push([tag, word]); };
    y.forEach((word, j) => {
      const next = at.slice(j).find((n) => n !== undefined) ?? x.length;
      while (i < next) put("del", x[i++]);
      if (at[j] === undefined) put("ins", word); else { put("", word); i++; }
    });
    while (i < x.length) put("del", x[i++]);
    return out.flatMap(([tag, words], n) => [n ? " " : "", tag ? el(tag, { textContent: words }) : words]);
  }
  function choose(n) {
    if (n === chosen && quote.dataset.n === model + n) return;
    chosen = n; quote.dataset.n = model + n;
    const [book, text] = data.sentences[n], out = changed()[n], [title, author] = data.books[book];
    quote.replaceChildren(...(out ? diff(text, out) : [text]));
    from.textContent = `${author}, ${title}`;
    draw();
  }
  const shown = (n) => data.sentences[n][1] !== null;
  const reds = () => Object.keys(changed()).map(Number).filter(shown);
  const at = (e) => {
    const r = canvas.getBoundingClientRect(), x = e.clientX - r.left, y = e.clientY - r.top;
    let best, near = 90;
    for (const [n, bx, by, w, p] of boxes) { const dx = Math.max(bx - x, 0, x - bx - w), dy = Math.max(by - y, 0, y - by - p), d = dx * dx + dy * dy - (changed()[n] !== undefined ? 12 : 0); if (d < near && shown(n)) { near = d; best = n; } }
    if (best !== undefined) choose(best);
  };
  async function start() {
    data = await (await fetch("books.json")).json();
    layout(); read(); choose(chosen);
    canvas.onpointermove = canvas.onpointerdown = at;
    $(".quote .next").onclick = () => { const list = reds(); choose(list.find((n) => n > chosen) ?? list[0]); };
    who.forEach((b) => b.onclick = () => { model = b.dataset.model; who.forEach((x) => x.setAttribute("aria-pressed", String(x === b))); choose(reds()[0]); read(); });
    new ResizeObserver(() => { layout(); draw(); }).observe(canvas);
    canvas.dataset.ready = "";
  }
  onSight(canvas, start, { threshold: .15 });
}

// The benchmarks page: one switch for every table with both kinds of row. site.css shows the rows.
const flip = $('.view [role="switch"]');
const rows = () => $$(".metrics tbody tr").filter((r) => r.offsetHeight), rowId = (r) => r.closest("table").dataset.table + $("td", r).dataset.model.replace("-model", "");
if (flip) flip.onclick = () => {
  const from = new Map(rows().map((r) => [rowId(r), r.getBoundingClientRect().top]));  // a click during a slide goes on from there
  const bare = $("main").classList.toggle("bare");
  flip.setAttribute("aria-checked", String(!bare));
  if (calm.matches) return;
  const now = rows();
  now.forEach((r) => r.getAnimations().forEach((a) => a.cancel()));
  const moved = now.map((r) => from.get(rowId(r)) - r.getBoundingClientRect().top);
  now.forEach((r, i) => { if (Math.abs(moved[i]) >= 1) r.animate([{ translate: `0 ${moved[i]}px` }, { translate: "0 0" }], { duration: 480, easing: "cubic-bezier(.3,.8,.2,1)" }); });
};
