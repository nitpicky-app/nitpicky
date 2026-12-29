// Read aloud's engine without the model: what is handed to it to say, how text is cut into its pieces, and the sound file. Run: node extension/tests/engine/test-pocket-tts.js
const PUBLIC = require("path").join(__dirname, "..", "..", "public");
const assert = require("node:assert"), fs = require("node:fs"), path = require("node:path");
require("../../public/pocket-tts.js");
const { asSpoken, encode, readTokenizer, wav } = globalThis.NitpickyPocket;
// Text the model misreads on its own (heard with a speech recognizer), and how it should be said.
for (const [text, said] of [
  ["The ticket costs $3.50 at the door.", "The ticket costs three dollars and fifty cents at the door."],
  ["We paid $1,250 for the repair.", "We paid one thousand two hundred fifty dollars for the repair."],
  ["The company raised $4.5M last year.", "The company raised four point five million dollars last year."],
  ["It raised $2 billion, not $1 or $0.99.", "It raised two billion dollars, not one dollar or ninety-nine cents."],
  ["It was £20 cheaper, or about €23.", "It was twenty pounds cheaper, or about twenty-three euros."],
  ["Sales rose 12% in March.", "Sales rose 12 percent in March."],
  ["The meeting is at 3:30 pm on Friday.", "The meeting is at three thirty pm on Friday."],
  ["Doors open at 9:05 and close at 17:00.", "Doors open at nine oh five and close at seventeen hundred."],
  ["Be there at 8:00 am or 10:00.", "Be there at eight am or ten o'clock."],
  ["It's due on 12/05/2026.", "It's due on December fifth, twenty twenty-six."],
  ["It's due on 25/12/2007.", "It's due on December twenty-fifth, two thousand seven."],
  ["The file is dated 2026-12-05.", "The file is dated December fifth, twenty twenty-six."],
  ["She was born on May 3rd, 1998.", "She was born on May 3rd, 1998."],
  ["There were 1,204 people and 37 dogs.", "There were one thousand two hundred four people and 37 dogs."],
  ["Version 2.10 fixed 3 bugs.", "Version two point one zero fixed 3 bugs."],
  ["Call me at 555-0142.", "Call me at five five five, zero one four two."],
  ["Call 415-555-0142 now.", "Call four one five, five five five, zero one four two now."],
  ["Turn to pages 14-18.", "Turn to pages 14 to 18."],
  ["From 2019–2021 it grew.", "From 2019 to 2021 it grew."],
  ["He ran 5 km in 24 min.", "He ran 5 kilometers in 24 minutes."],
  ["Add 1 kg and 250 ml.", "Add 1 kilogram and 250 milliliters."],
  ["It's 72°F outside, so about 22 °C.", "It's 72 degrees Fahrenheit outside, so about 22 degrees Celsius."],
  ["Dr. Lee vs. the city.", "Dr. Lee versus the city."],
  ["Email me at sam@example.com or see https://www.example.org/help.", "Email me at sam at example dot com or see example dot org slash help."],
  ["The ratio is 3/4, or roughly 1:2.", "The ratio is three quarters, or roughly 1 to 2."],
  ["In the 1990s, e.g. in 1994, it was #1.", "In the 1990s, for example in 1994, it was number 1."],
  ["Salt & pepper, i.e. 2 + 2 etc.", "Salt and pepper, that is 2 plus 2 et cetera."],
  ["I'm -$20 down on a US$40 bet.", "I'm minus twenty dollars down on a forty dollars bet."],
  ["Tickets are $5-10, open 10:30-11:45 am.", "Tickets are five dollars to ten dollars, open ten thirty to eleven forty-five am."],
  ["See github.com. COVID-19, F-16, 24/7, v1.2.3, Node.js.", "See github dot com. COVID-19, F-16, 24/7, v1.2.3, Node.js."],
  ["NASA and the FBI said so.", "NASA and the FBI said so."],
  ["It's -5 degrees; the well-known 3-year plan.", "It's minus 5 degrees; the well-known 3-year plan."],
  ["I met him in the park. Don't go!", "I met him in the park. Don't go!"],
  ["and/or, his/her, A+ grade, C++", "and/or, his/her, A+ grade, C++"],
]) assert.strictEqual(asSpoken(text), said);
const big = "9".repeat(40);
assert.strictEqual(asSpoken(`$${big}`).includes("undefined"), false, "a number too long to name is read digit by digit");

// The model's own pieces, when its files are here.
const model = path.join(PUBLIC, "../../data/pocket-tts/tokenizer.model");
if (fs.existsSync(model)) {
  const tokenizer = readTokenizer(new Uint8Array(fs.readFileSync(model))), names = new Map([...tokenizer.pieces].map(([piece, [id]]) => [id, piece]));
  assert.strictEqual(tokenizer.pieces.size > 3000, true);
  assert.strictEqual(encode(tokenizer, "Hello there,  world.").map((id) => names.get(id)).join("").replace(/▁/g, " ").trim(), "Hello there, world.");
}
const file = wav(new Float32Array([0, 1, -1]));
assert.strictEqual(file.size, 50);

// A file comes from its first home, from our copy when that one is gone, and is kept.
(async () => {
  const kept = new Map(), asked = [], real = { fetch: globalThis.fetch, caches: globalThis.caches };
  let gone = true;
  globalThis.caches = { open: async () => ({ match: async (url) => kept.get(url), put: async (url, reply) => { kept.set(url, reply); } }) };
  globalThis.fetch = async (url) => { asked.push(new URL(url).pathname.split("/")[1]); return gone && url.includes("/KevinAHM/") ? new Response("", { status: 404 }) : new Response(new Uint8Array([7])); };
  const { download } = globalThis.NitpickyPocket;
  assert.deepStrictEqual([...(await download("tokenizer.model"))], [7]);
  assert.deepStrictEqual(asked, ["KevinAHM", "motrky"]);
  await download("tokenizer.model");
  assert.strictEqual(asked.length, 2, "kept: not fetched again");
  gone = false;
  await download("alba.safetensors");
  assert.deepStrictEqual(asked.slice(2), ["kyutai"]);
  globalThis.fetch = async () => { throw new TypeError("offline"); };
  await assert.rejects(download("jane.safetensors"), /offline/);
  Object.assign(globalThis, real);
  console.log("ALL CHECKS PASSED");
})();
