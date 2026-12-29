// Google Docs, layout reader. Docs draws its pages as SVG with a rect per run of text, the words in the rect's aria-label
// (it does so for an extension that sets window._docs_annotate_canvas_by_ext, see bridge.js). This puts those runs in the document's own text,
// which the bridge gives, and turns an offset range in that text into screen rects for an underline.
//
// The idea of reading the drawn text rects and placing them in the document's text, and of measuring a slice of a run with a canvas font,
// follows Harper's Google Docs support (github.com/Automattic/harper, Apache License 2.0: chrome-plugin googleDocs.ts, googleDocsLayout.ts and
// lint-framework googleDocsUtilities.ts). The code here is our own, and simpler: it only places whole drawn paragraphs it can prove, by matching
// each paragraph's letters against the text and accepting one match only. A paragraph it can't place gets no underline (a missed one, never a
// misplaced one).
(() => {
  // Letters only: what Docs puts between runs (spaces, no-break spaces, tabs, table and line-break marks) differs between the drawn labels
  // and the text, so it is left out when matching.
  const SKIP = /[\s\u0000-\u001f]/;
  let kept = null;  // the last text compacted: the text is the same for many reads (scrolling), and is the long one
  const compact = (text) => {
    if (kept && kept.text === text) return kept.result;
    let letters = "";
    const at = [];  // where each letter is in the text
    for (let i = 0; i < text.length; i++) if (!SKIP.test(text[i])) { letters += text[i]; at.push(i); }
    const result = { letters, at };
    if (text.length > 2000) kept = { text, result };
    return result;
  };

  // The drawn runs, as the page shows them now.
  function readSegments(editor) {
    const out = [];
    for (const node of editor.querySelectorAll("rect[aria-label]")) {
      const label = node.getAttribute("aria-label");
      if (!label) continue;
      const r = node.getBoundingClientRect();
      if (!(r.width > 0 && r.height > 0)) continue;  // not drawn (also catches NaN)
      out.push({ label, rect: { left: r.left, top: r.top, width: r.width, height: r.height }, font: node.getAttribute("data-font-css") || "", group: node.closest('g[role="paragraph"]') });
    }
    return out;
  }

  // Reading order within a paragraph: line by line, left to right in a line.
  const inOrder = (a, b) => (Math.abs(a.rect.top - b.rect.top) < Math.min(a.rect.height, b.rect.height) / 2 ? a.rect.left - b.rect.left : a.rect.top - b.rect.top);

  // A paragraph of the text starts at its line start and ends at its line end (spaces apart).
  const lineStart = (text, i) => { let k = i - 1; while (k >= 0 && text[k] !== "\n" && /[ \t ]/.test(text[k])) k--; return k < 0 || text[k] === "\n"; };
  const lineEnd = (text, i) => { let k = i; while (k < text.length && text[k] !== "\n" && /[ \t ]/.test(text[k])) k++; return k >= text.length || text[k] === "\n"; };

  // Reads the editor against the document's text: { segments, paragraphs }. A segment is a drawn run with its start and end in the text; a
  // paragraph is the first segment's start to the last one's end. A drawn paragraph is placed only if its letters occur in the text exactly once
  // (at a line's start and end if any occurrence is, else anywhere), so a repeated line, or one that is not in the text, is skipped.
  function read(editor, native) {
    const doc = compact(native), groups = new Map(), loose = [];
    for (const s of readSegments(editor)) {
      if (!s.group) { loose.push([s]); continue; }
      if (!groups.has(s.group)) groups.set(s.group, []);
      groups.get(s.group).push(s);
    }
    const segments = [], paragraphs = [];
    for (const members of [...groups.values(), ...loose]) {
      members.sort(inOrder);
      const parts = members.map((s) => compact(s.label).letters);
      const whole = parts.join("");
      if (!whole) continue;
      const found = [];
      for (let from = doc.letters.indexOf(whole); from >= 0; from = doc.letters.indexOf(whole, from + 1)) found.push(from);
      const first = (i) => doc.at[i], last = (i) => doc.at[i + whole.length - 1] + 1;
      const tight = found.filter((i) => lineStart(native, first(i)) && lineEnd(native, last(i)));
      const at = tight.length === 1 ? tight[0] : !tight.length && found.length === 1 ? found[0] : -1;
      if (at < 0) continue;
      let used = at;
      for (let i = 0; i < members.length; i++) {
        if (!parts[i]) continue;
        const start = doc.at[used], end = doc.at[used + parts[i].length - 1] + 1;
        used += parts[i].length;
        // lead: the label's own spaces before its first letter, which the run's box includes
        segments.push({ start, end, label: members[i].label, lead: members[i].label.length - members[i].label.trimStart().length, rect: members[i].rect, font: members[i].font });
      }
      const here = segments.filter((s) => s.start >= first(at) && s.end <= last(at));
      paragraphs.push({ start: first(at), end: last(at), text: native.slice(first(at), last(at)), segments: here });
    }
    segments.sort((a, b) => a.start - b.start);
    paragraphs.sort((a, b) => a.start - b.start);
    return { native, segments, paragraphs };
  }

  // ponytail: a run is measured as its own text, so a run whose label differs from the text (other spaces) is a few pixels off; fine for an underline.
  const byLength = (font, text) => text.length;

  // The screen rects (one per run it touches) for the text from start to end. `measure(font, text)` is a width in any unit; the browser passes
  // a canvas measure of the run's font, so a wide letter takes its width. Only the ratio is used, so Docs' zoom doesn't matter.
  function rectsFor(layout, start, end, measure = byLength) {
    const out = [];
    for (const s of layout.segments) {
      const a = Math.max(start, s.start), b = Math.min(end, s.end);
      if (a >= b) continue;
      const label = s.label.replace(/ /g, " "), total = measure(s.font, label);
      const lead = measure(s.font, label.slice(0, s.lead));
      const x = (offset) => (total > 0 ? Math.min(s.rect.width, Math.max(0, s.rect.width * (lead + measure(s.font, layout.native.slice(s.start, offset))) / total)) : 0);
      const left = s.rect.left + x(a), right = s.rect.left + Math.max(x(b), x(a) + 1);
      out.push({ left, top: s.rect.top, width: right - left, height: s.rect.height, right, bottom: s.rect.top + s.rect.height });
    }
    return out;
  }

  const api = { readSegments, read, rectsFor };
  if (typeof module !== "undefined") module.exports = api;
  else globalThis.NitpickyGDocsLayout = api;
})();
