// The extension's grammar engine (extension/public) in a worker of the demo page. The model's files come from Hugging Face once and stay in this
// site's own storage in the browser. The page asks { load } and { id, text }; it hears { missing }, { got }, { ready }, { id, suggestions } and { error }.
const model = new URL(location.href).searchParams.get("model"), thorough = model === "thorough";
self.chrome = { runtime: { id: "demo", getURL: (path) => new URL(path, location.href).href, sendMessage: relay } };  // what the extension's worker does for these files
importScripts("ai-tells.js", "writing-tools.js", "llm-engine.js", "word-split.js", "bpe.js", "tagger-core.js", "tagger-engine.js", "heads.js", "runons.js", "spell.js", "rules.js", "rules-new.js", "text-stage.js", "mlm.js", "grammar-engine.js");
const llm = NitpickyLLM;
llm.thorough = thorough;

async function relay(m) {
  if (m.type === "nitpicky-tag") return NitpickyGrammar.correct(m.sentence, { thorough: m.thorough, doc: m.doc || [], caps: m.caps !== false, text: m.text, rules: m.rules, afterStop: m.afterStop === true });
  if (m.type === "nitpicky-text-stage") {
    const trace = new llm.Trace(m.merged);
    let more = false;
    const merged = await NitpickyGrammar.textStage(m.original, m.merged, { rules: m.rules, trace, onMore: () => { more = true; } });
    return { merged, owners: trace.owners(), more };
  }
  return null;
}

// Thorough is Standard with a larger tagger beside it, so the two share a folder. The engine looks for models/grammar in the storage's root.
const files = (async () => {
  const base = await (await navigator.storage.getDirectory()).getDirectoryHandle(model === "light" ? "light" : "standard", { create: true });
  navigator.storage.getDirectory = async () => base;
  const models = await base.getDirectoryHandle("models", { create: true }), lists = await (await fetch("model-downloads.json")).json(), missing = [];
  for (const [id, slot] of thorough ? [["standard", "grammar"], ["thorough", "grammar-large"]] : [[model, "grammar"]]) {
    const folder = await models.getDirectoryHandle(slot, { create: true }), { repo, files } = lists.find((l) => l.id === id);
    for (const { name, path = name, bytes } of files) {
      const size = await folder.getFileHandle(name).then(async (f) => (await f.getFile()).size, () => -1);
      if (size !== bytes) missing.push({ folder, name, bytes, url: `https://huggingface.co/${repo}/resolve/main/${path}` });
    }
  }
  return missing;
})();

async function load() {
  let got = 0, told = 0;
  for (const { folder, name, url } of await files) {
    const answer = await fetch(url, { cache: "no-store" });  // kept here, not in the browser's cache as well
    if (!answer.ok) throw new Error(`${name}: ${answer.status}`);
    const to = await (await folder.getFileHandle(name, { create: true })).createWritable();
    await answer.body.pipeThrough(new TransformStream({ transform(part, out) {
      got += part.length;
      if (Date.now() - told > 200) { told = Date.now(); postMessage({ got }); }
      out.enqueue(part);
    } })).pipeTo(to);
  }
  postMessage({ got: Infinity });
  await relay({ type: "nitpicky-tag", sentence: "She go to school every day.", thorough });  // reads the models in
  postMessage({ ready: true });
}

const failed = (e) => { console.error(e); postMessage({ error: e.name === "QuotaExceededError" ? "This browser hasn't enough free space for the model." : `The model couldn't be loaded (${e.message}).` }); };
files.then((missing) => postMessage({ missing: missing.reduce((n, f) => n + f.bytes, 0) })).catch(failed);

self.onmessage = ({ data: { load: wanted, id, text } }) => {
  if (wanted) return void load().catch(failed);
  const look = () => {
    const suggestions = llm.check(text), status = llm.status();
    if (status === "checking") return;  // the engine calls again as answers come
    llm.onChange = null;
    postMessage(status === "offline" ? { id, failed: true } : { id, suggestions, partial: status === "partial" });
  };
  llm.onChange = look;  // a newer text replaces an older one
  look();
};
