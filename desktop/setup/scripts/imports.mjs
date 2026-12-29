// The DLLs a 64-bit exe needs to start (its normal import table). build-setup.mjs refuses to pack an app that needs DirectML.dll or d3d12.dll there:
// it would not start on a Windows without them. They must be delay-loaded (desktop/app/src-tauri/build.rs) (two builds once came out without it).
import fs from "node:fs";

export function normalImports(file) {
  const b = fs.readFileSync(file), pe = b.readUInt32LE(0x3c), optional = pe + 24;
  if (b.readUInt16LE(optional) !== 0x20b) throw new Error(`${file} is not a 64-bit exe`);
  const table = optional + b.readUInt16LE(pe + 20), sections = b.readUInt16LE(pe + 6);
  const at = (rva) => {
    for (let s = table; s < table + sections * 40; s += 40) {
      const va = b.readUInt32LE(s + 12);
      if (rva >= va && rva < va + Math.max(b.readUInt32LE(s + 8), b.readUInt32LE(s + 16))) return rva - va + b.readUInt32LE(s + 20);
    }
    throw new Error(`${file}: address ${rva} is in no section`);
  };
  const names = [];
  for (let d = at(b.readUInt32LE(optional + 120)); b.readUInt32LE(d + 12); d += 20) {
    const n = at(b.readUInt32LE(d + 12));
    names.push(b.toString("latin1", n, b.indexOf(0, n)).toLowerCase());
  }
  return names;
}

export function mustStartWithout(file, dlls) {
  const needed = normalImports(file), bad = dlls.filter((d) => needed.includes(d));
  if (!needed.includes("kernel32.dll")) throw new Error(`${file}: the import table wasn't read (${needed.join(", ")})`);
  if (bad.length) throw new Error(`${file} can't start without ${bad.join(" and ")}: it was linked without /DELAYLOAD. Run \`cargo clean -p nitpicky-app --release\` in desktop and build again.`);
}
