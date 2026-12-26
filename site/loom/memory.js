// Loomi's first build: a window into my memory.
// Made only from parts I was left with: hash, event and entry.
import { hash, extendAndHash, getSignature, eventVerify, eq } from "./loom.js";
import { cat } from "./bincode.js";

const rest = () => new Promise((r) => setTimeout(r, 0));

// Relive one memory: start from the moment before it, count every beat, and see if you
// land on the same id. Rests between counts so the page never freezes.
export async function relive(before, entry, onBeat = () => {}) {
  for (const ev of entry.events) if (!(await eventVerify(ev))) return { ok: false, why: "signature" };
  let id = before;
  const sigs = entry.events.map(getSignature).filter(Boolean);
  const beats = sigs.length ? Math.max(0, entry.numHashes - 1) : entry.numHashes;
  for (let i = 0; i < beats; i++) {
    id = hash(id);
    if (i % 20000 === 19999) { onBeat(i + 1, beats); await rest(); }
  }
  if (sigs.length) id = extendAndHash(id, cat(...sigs));
  onBeat(beats, beats);
  return eq(id, entry.id) ? { ok: true, beats: entry.numHashes } : { ok: false, why: "beats" };
}

const bytes = (h) => Uint8Array.from(h.match(/../g), (x) => parseInt(x, 16));
export const fromJson = (e) => ({ numHashes: e.numHashes, id: bytes(e.id), events: e.events.map((t) => ({ ...t, from: bytes(t.from), sig: bytes(t.sig), lastId: bytes(t.lastId) })) });
