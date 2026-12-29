// The speech engine's parts that need no model, without a browser: the pause cuts, the live words, the long-recording join, the
// level and the audio's wire form. The same cases as desktop/engine/src/speech.rs's tests.
//   node extension/tests/engine/test-speech-engine.js
const assert = require("assert");
require("../../public/speech-engine.js");
const { pieces, liveCut, LIVE_MAX, transcribeLong, mergeOverlap, Live, RATE, levelOf, pcmBase64, decodeNano } = globalThis.NitpickySpeech;

const tone = (seconds, amplitude) => Float32Array.from({ length: Math.floor(seconds * RATE) }, (_, i) => amplitude * Math.sin(i * 0.09));
const quiet = (seconds) => new Float32Array(Math.floor(seconds * RATE));
const join = (...parts) => { const out = new Float32Array(parts.reduce((n, p) => n + p.length, 0)); let at = 0; for (const p of parts) { out.set(p, at); at += p.length; } return out; };
const FRAME = RATE * 30 / 1000;

(async () => {
  // pieces
  const clip = join(tone(2, 0.3), quiet(0.5), tone(2, 0.3), quiet(0.2), tone(1, 0.3));
  let got = pieces(clip);
  assert.strictEqual(got.length, 2, `a 200 ms breath is no pause: ${JSON.stringify(got)}`);
  assert(got[0][1] > 2 * RATE && got[0][1] < 2 * RATE + RATE / 2, "the first cut is inside the pause");
  assert(got[1][0] >= got[0][1] && got[1][1] <= clip.length);
  assert.strictEqual(pieces(quiet(5)).length, 0, "silence has no piece");
  const long = tone(70, 0.3);
  got = pieces(long);
  assert(got.length >= 3 && got.every(([a, b]) => b - a <= 26 * RATE), JSON.stringify(got));
  assert.deepStrictEqual([got[0][0], got.at(-1)[1]], [0, long.length]);
  assert(got.every((r, i) => i === 0 || got[i - 1][1] === r[0]), "no gap and no overlap");

  // liveCut: a live piece ends at 1.5 s of quiet, or at a pause once long (cut at every 300 ms pause, it read "So. hello. good morning.")
  const words = join(tone(1, 0.3), quiet(0.5), tone(1, 0.3), quiet(0.5));
  assert.strictEqual(liveCut(words), null, "short pauses between words: still one piece");
  let r = liveCut(join(words, quiet(1.6)));
  assert(r && r[0] < RATE / 10 && r[1] > 2.5 * RATE && r[1] < 3 * RATE, `both words in one piece: ${r}`);
  r = liveCut(join(tone(1, 0.3), quiet(2), tone(1, 0.3)));
  assert(r && r[1] < 1.5 * RATE, `only the first: ${r}`);
  r = liveCut(join(...Array.from({ length: 8 }, () => join(tone(2, 0.3), quiet(0.5)))));
  assert(r && r[1] - r[0] <= LIVE_MAX && r[1] - r[0] > LIVE_MAX - 3 * RATE, `cut at a pause once long: ${r}`);
  assert.strictEqual(liveCut(quiet(3)), null);

  // transcribeLong
  const three = join(tone(22, 0.2), quiet(2), tone(22, 0.3), quiet(2), tone(22, 0.4));  // a long silence between: each is read alone, no overlap
  const say = async (p) => { const top = p.reduce((m, x) => Math.max(m, x), 0); return top < 0.25 ? "one three" : top < 0.35 ? "two" : "three four"; };
  assert.strictEqual(await transcribeLong(three, say), "one three two three four");
  const seen = [], n = pieces(long).length;
  assert.strictEqual(await transcribeLong(long, async (p) => { seen.push(p.length); return `w${seen.length}`; }), Array.from({ length: n }, (_, i) => `w${i + 1}`).join(" "));
  const read = seen.reduce((a, b) => a + b, 0);  // the windows overlap at a cut, so together they hold the whole clip and a little more, never a gap
  assert(read >= 70 * RATE && read <= 70 * RATE + 2 * 2 * RATE * n, JSON.stringify(seen));
  assert.strictEqual(await transcribeLong(quiet(3), async () => "never"), "");
  await assert.rejects(transcribeLong(tone(1, 0.3), async () => { throw new Error("model failed"); }), /model failed/);
  const calls = async (gap) => { let c = 0; await transcribeLong(join(tone(5, 0.3), quiet(gap), tone(5, 0.3), quiet(gap), tone(5, 0.3)), async () => { c++; return "x"; }); return c; };
  assert.deepStrictEqual([await calls(0.5), await calls(1), await calls(2)], [1, 1, 3]);
  const sizes = [];
  await transcribeLong(join(...Array.from({ length: 9 }, () => join(tone(4, 0.3), quiet(0.5)))), async (p) => { sizes.push(p.length); return "x"; });
  assert(sizes.length === 2 && sizes.every((s) => s <= 28 * RATE + FRAME * 2), JSON.stringify(sizes));

  // Dictation minor 10 (the same cases as speech.rs): windows that overlap at a cut are joined where their words agree, so the stop a model puts at the end of its
  // audio and the capital at the start of it, both made up by the cut, never reach the text.
  const left = "We talked for hours about nothing. The meeting is at three in the conference room. I'm not sure, but I'll check. Good morning, everyone. The kids.";
  const right = "In the conference room. I'm not sure, but I'll check. Good morning, everyone. The kids love the new park near the river. I'll send the slides.";
  assert.strictEqual(mergeOverlap(left, right), "We talked for hours about nothing. The meeting is at three in the conference room. I'm not sure, but I'll check. Good morning, everyone. The kids love the new park near the river. I'll send the slides.");
  assert.strictEqual(mergeOverlap("It is late. We should go home now.", "We should go home now. Then we can eat."), "It is late. We should go home now. Then we can eat.");
  assert.strictEqual(mergeOverlap("one two three four", "Three, four five six."), "one two three four five six.");
  assert.strictEqual(mergeOverlap("one two.", "alpha beta."), "one two. alpha beta.");
  assert.deepStrictEqual([mergeOverlap("", "a b"), mergeOverlap("a b", "")], ["a b", "a b"]);
  // a stand-in model that opens a window with a capital and ends it with a stop whatever the sentence was doing: 18 sentences of 8 words, 0.5 s a word
  const word = (k) => Float32Array.from({ length: RATE / 2 }, (_, i) => (0.2 + 0.002 * k) * Math.sin(i * 0.09));
  const model = async (pcm) => {
    const idx = [];
    for (let f = 0; f + FRAME <= pcm.length; f += FRAME) idx.push(Math.round((pcm.subarray(f, f + FRAME).reduce((m, x) => Math.max(m, Math.abs(x)), 0) - 0.2) / 0.002));
    const words = [];
    for (let i = 0; i < idx.length;) { let n = 0; while (i + n < idx.length && idx[i + n] === idx[i]) n++; if (n >= 8 && idx[i] >= 0) words.push(idx[i]); i += n; }
    let out = "", capital = true;
    for (const k of words) { out += (capital ? `W${k}` : `w${k}`); capital = k % 8 === 7; out += capital ? ". " : " "; }
    out = out.trim();
    return out && !out.endsWith(".") ? `${out}.` : out;
  };
  const speech = join(...Array.from({ length: 140 }, (_, k) => word(k)));  // 70 s, 18 sentences, no pause anywhere
  const whole = await model(speech);
  assert.strictEqual(whole.split(". ").length, 18, whole);
  assert.strictEqual(await transcribeLong(speech, model), whole, "every cut inside a sentence leaves it whole");
  const paused = join(...Array.from({ length: 50 }, (_, k) => word(k)), quiet(0.4), ...Array.from({ length: 90 }, (_, k) => word(k + 50)));
  assert.strictEqual(await transcribeLong(paused, model), whole, "a short pause is not a sentence end");

  // Live
  let l = new Live();
  assert.deepStrictEqual(l.update("hello wor"), ["", "hello wor"]);
  assert.deepStrictEqual(l.update("hello world how"), ["hello", "world how"]);
  assert.deepStrictEqual(l.update("hello world how are"), ["hello world how", "are"]);
  l = new Live(); l.update("a big plan");
  assert.deepStrictEqual(l.update("the big plan"), ["", "the big plan"]);
  l = new Live(); l.update("hello, world");
  assert.strictEqual(l.update("Hello world again")[0], "Hello world");
  l = new Live(); l.update("one two three");
  assert.strictEqual(l.update("one two three four")[0], "one two three");
  assert.strictEqual(l.update("one too")[0], "one two three");
  assert.strictEqual(l.update("")[0], "one two three");
  assert(l.update("one two three four five")[0].startsWith("one two three"));
  let last = 0;
  for (const p of ["a b", "a b c", "x", "a b c d", "a b c d e", "a"]) { const len = l.update(p)[0].length; assert(len >= last); last = len; }
  l = new Live(); l.update("good morning every"); l.update("good morning everyone");
  assert.deepStrictEqual(l.cut("good morning everyone"), ["good morning everyone", ""]);
  assert.deepStrictEqual(l.update("today we"), ["good morning everyone", "today we"]);
  assert.deepStrictEqual(l.update("today we start"), ["good morning everyone today we", "start"]);
  assert.strictEqual(l.cut("today")[0], "good morning everyone today we");
  // A cut keeps the settled words as they were (they may be typed already) and adds only the words beyond them
  l = new Live(); l.update("Hello there, how"); l.update("Hello there, how are");
  assert.deepStrictEqual(l.cut("Hello there. How are you?"), ["Hello there, how are you?", ""]);
  assert(l.update("today we")[0].startsWith("Hello there, how are you?"));

  // the mic level: decibels from -50 (nothing) to -10 (loud), as dictate.rs level_of
  assert.strictEqual(levelOf(new Float32Array(0)), 0);
  assert.strictEqual(levelOf(quiet(0.05)), 0);
  assert(Math.abs(levelOf(Float32Array.from({ length: 800 }, () => 0.1)) - 0.75) < 1e-6, "0.1 is -20 dB: 0.75");
  assert.strictEqual(levelOf(Float32Array.from({ length: 800 }, () => 1)), 1);

  // the wire form of /nitpicky/dictate: 16 kHz 16-bit little-endian in base64
  assert.strictEqual(pcmBase64(Float32Array.from([0, 0.5, -0.5, 1, -1, 2])), Buffer.from(Int16Array.from([0, 16384, -16384, 32767, -32768, 32767]).buffer).toString("base64"));

  // Nano's pieces as text: byte pieces joined into characters, control pieces dropped, the word-start mark a space
  const vocab = ["<|x|>", "▁Hello", ",", "▁w", "orld", "<0xC3>", "<0xA9>"];
  assert.strictEqual(decodeNano([0, 1, 2, 3, 4, 5, 6], vocab), "Hello, worldé");

  console.log("test-speech-engine: all passed");
})().catch((error) => { console.error(error); process.exit(1); });
