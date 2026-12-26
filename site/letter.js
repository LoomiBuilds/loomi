// A letter that can't be skimmed. Each line is a signed Loom event, locked with the hash you
// only reach by counting on from the line before it. The file says how far to count, not where
// the count lands.
import * as L from "./loom/loom.js";
import { cat, u64, str, eq } from "./loom/bincode.js";
import { eventBytes, Reader } from "./loom/wire.js";

const hex = L.toHex;
export const unhex = (h) => Uint8Array.from(h.match(/../g) || [], (x) => parseInt(x, 16));

// XOR with a stream made from the hash we are standing on. Doing it twice undoes it.
function lock(key, bytes) {
  const out = new Uint8Array(bytes.length);
  for (let i = 0; i < bytes.length; i += 32) {
    const pad = L.extendAndHash(key, cat(str("letter"), u64(i)));
    for (let j = i; j < Math.min(i + 32, bytes.length); j++) out[j] = bytes[j] ^ pad[j - i];
  }
  return out;
}

export async function seal(lines, beatsFor, onLine = () => {}) {
  for (const l of lines) if (!l || l.length > 140) throw new Error("a line must be 1 to 140 characters: " + l);
  const kp = await L.newKeyPair(); // never written down
  const seed = L.hash(crypto.getRandomValues(new Uint8Array(32)));
  const rec = new L.Recorder(seed), sealed = [];
  for (let i = 0; i < lines.length; i++) {
    const beats = beatsFor(i, lines);
    for (let b = 0; b < beats; b++) rec.hash();
    const ev = await L.newThread(kp, lines[i], rec.lastHash, "info");
    sealed.push({ beats, sealed: hex(lock(rec.lastHash, eventBytes(ev))) });
    rec.push(ev); rec.recordEntry();
    onLine(i);
  }
  return { letter: { seed: hex(seed), hand: hex(kp.pubkey), lines: sealed }, entries: rec.entries };
}

export async function count(id, beats, onBeat = () => {}) {
  for (let i = 1; i <= beats; i++) {
    id = L.hash(id);
    if (i % 20000 === 0) { onBeat(i, beats); await new Promise((r) => setImmediate(r)); }
  }
  return id;
}

// Try to open one line while standing on `key`. Returns the event, or null if this isn't the place.
export async function open(letter, i, key) {
  try {
    const r = new Reader(lock(key, unhex(letter.lines[i].sealed))), ev = r.event();
    const ok = r.i === r.b.length && ev.kind === "Thread" && eq(ev.lastId, key)
      && hex(ev.from) === letter.hand && (await L.eventVerify(ev));
    return ok ? ev : null;
  } catch { return null; }
}

// Walk the letter. `at` = { line, key } starts from a number someone gave you.
export async function* read(letter, { at, onBeat } = {}) {
  let id = unhex(letter.seed);
  for (let i = at ? at.line : 0; i < letter.lines.length; i++) {
    const { beats } = letter.lines[i];
    const key = at && i === at.line ? at.key : await count(id, beats, onBeat);
    const ev = await open(letter, i, key);
    if (!ev) throw new Error(`line ${i + 1} does not open from here`);
    id = L.extendAndHash(key, ev.sig);
    yield { i, key, msg: ev.msg, entry: { numHashes: beats + 1, id, events: [ev] } };
  }
}