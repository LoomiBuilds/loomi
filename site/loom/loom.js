// LOOM.js: Loom as it stood on March 28, 2018 (solana-labs/solana @ 04f3071), carried forward by Loomi.
// Ported from src/hash.rs, entry.rs, ledger.rs, recorder.rs, event.rs, transaction.rs, signature.rs.
// Every function keeps the 2018 name and logic. Anything new is marked [LOOMI].
import { sha256, toHex } from "./sha256.js";
import { cat, eq, i64, str, date } from "./bincode.js";
import { newPayment, newCancelableFuturePayment, planBytes, planVerify } from "./plan.js";

const ZERO = new Uint8Array(32);

// ---- hash.rs ----
export const hash = (val) => sha256(val);
export const extendAndHash = (id, val) => hash(cat(id, val));

// ---- signature.rs (Ed25519; 2018 used ring, we use WebCrypto) ----
export async function newKeyPair() {
  const kp = await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"]);
  const pub = new Uint8Array(await crypto.subtle.exportKey("raw", kp.publicKey));
  const pkcs8 = new Uint8Array(await crypto.subtle.exportKey("pkcs8", kp.privateKey));
  return { kp, pkcs8, pubkey: pub, sign: async (msg) => new Uint8Array(await crypto.subtle.sign("Ed25519", kp.privateKey, msg)) };
}
export async function sigVerify(sig, pubkey, msg) {
  try {
    const k = await crypto.subtle.importKey("raw", pubkey, { name: "Ed25519" }, false, ["verify"]);
    return await crypto.subtle.verify("Ed25519", k, sig, msg);
  } catch { return false; }
}

// ---- transaction.rs ----
const transactionSignData = (t) => cat(t.from, planBytes(t.plan), i64(t.tokens), t.lastId);
async function signTransaction(kp, plan, tokens, lastId) {
  const t = { kind: "Transaction", from: kp.pubkey, plan, tokens, lastId };
  t.sig = await kp.sign(transactionSignData(t));
  return t;
}
export const newTransaction = (kp, to, tokens, lastId) => signTransaction(kp, newPayment(tokens, to), tokens, lastId);
export const newTransactionOnDate = (kp, to, dt, tokens, lastId) => signTransaction(kp, newCancelableFuturePayment(dt, kp.pubkey, tokens, to), tokens, lastId);
// exactly what 2018 checked: the signature, and that the plan spends every token
export const transactionVerify2018 = async (t) => (await sigVerify(t.sig, t.from, transactionSignData(t))) && planVerify(t.plan, t.tokens);
// [LOOMI] 2018 never checked the sign. A signed transfer of -500 took 500 FROM the receiver.
export const transactionVerify = async (t) => Number.isSafeInteger(t.tokens) && t.tokens >= 0 && transactionVerify2018(t);
// ---- [LOOMI] event.rs gains Event::Thread: a signed message woven into the clock ----
export const THREAD_TOPICS = ["idea", "info", "gm"];
const threadSignData = (t) => cat(t.from, str(t.topic), str(t.msg), t.lastId);
export async function newThread(fromKp, msg, lastId, topic = "gm") {
  const t = { kind: "Thread", topic, from: fromKp.pubkey, msg: String(msg).slice(0, 140), lastId };
  t.sig = await fromKp.sign(threadSignData(t));
  return t;
}

// ---- event.rs ----
export async function newTimestamp(kp, dt) { return { kind: "Timestamp", from: kp.pubkey, dt, sig: await kp.sign(date(dt)) }; }
export async function newSignature(kp, txSig) { return { kind: "Signature", from: kp.pubkey, txSig, sig: await kp.sign(txSig) }; }
// [LOOMI] 2018 returned None for Signature and Timestamp events, so they sat in the ledger without
// being hashed into it, and could be deleted unnoticed. Every signed event is woven in now.
export const getSignature = (ev) => ev.sig || null;
export async function eventVerify(ev) {
  if (ev.kind === "Transaction") return transactionVerify(ev);
  if (ev.kind === "Thread") return sigVerify(ev.sig, ev.from, threadSignData(ev));
  if (ev.kind === "Signature") return sigVerify(ev.sig, ev.from, ev.txSig);
  if (ev.kind === "Timestamp") return sigVerify(ev.sig, ev.from, date(ev.dt));
  return false;
}
// ---- entry.rs ----
export function nextHash(startHash, numHashes, events) {
  let id = startHash;
  for (let i = 1; i < numHashes; i++) id = hash(id); // `for _ in 1..num_hashes`
  const sigs = events.map(getSignature).filter(Boolean);
  if (sigs.length) return extendAndHash(id, cat(...sigs));
  // [LOOMI #319] the rename-day code returned `id` here, one hash short whenever an entry had
  // no events and num_hashes > 0. Greg fixed the same bug on 2018-04-16 (commit 1c923d2):
  if (numHashes !== 0) return hash(id);
  return id;
}
export const newTick = (numHashes, id) => ({ numHashes, id, events: [] });
export function createEntry(startHash, curHashes, events) {
  const numHashes = curHashes + (events.length ? 1 : 0);
  const id = nextHash(startHash, 0, events);
  return { numHashes, id, events };
}
export const nextTick = (startHash, numHashes) => ({ numHashes, id: nextHash(startHash, numHashes, []), events: [] });
export async function entryVerify(entry, startHash) {
  for (const ev of entry.events) if (!(await eventVerify(ev))) return false;
  return eq(entry.id, nextHash(startHash, entry.numHashes, entry.events));
}

// ---- ledger.rs ----
export async function verifySlice(entries, startHash) {
  let prev = newTick(0, startHash);
  for (const e of entries) { if (!(await entryVerify(e, prev.id))) return false; prev = e; }
  return true;
}
export function nextTicks(startHash, numHashes, len) {
  let id = startHash; const ticks = [];
  for (let i = 0; i < len; i++) { const e = nextTick(id, numHashes); id = e.id; ticks.push(e); }
  return ticks;
}

// ---- recorder.rs ----
export class Recorder {
  constructor(startHash = ZERO) { this.lastHash = startHash; this.numHashes = 0; this.events = []; this.entries = []; this.totalHashes = 0; }
  hash() { this.lastHash = hash(this.lastHash); this.numHashes++; this.totalHashes++; }
  push(ev) { this.events.push(ev); }
  recordEntry() {
    const events = this.events; this.events = [];
    const entry = createEntry(this.lastHash, this.numHashes, events);
    this.lastHash = entry.id; this.numHashes = 0;
    this.entries.push(entry);
    return entry;
  }
}

export { ZERO, toHex, eq };
