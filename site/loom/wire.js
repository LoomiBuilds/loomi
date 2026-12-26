// How Loom's parts talk to each other: bincode-style bytes for events, entries, and the
// Request / Response messages from src/accountant_skel.rs @ 04f3071.
import { cat, i64, u32, u64, str, date } from "./bincode.js";
import { planBytes, Timestamp, Signature } from "./plan.js";

const u8 = (n) => Uint8Array.of(n);
const vec = (items, f) => cat(u64(items.length), ...items.map(f));

// ---- write ----
export const transactionBytes = (t) => cat(t.from, planBytes(t.plan), i64(t.tokens), t.lastId, t.sig);
export function eventBytes(ev) {
  if (ev.kind === "Transaction") return cat(u32(0), transactionBytes(ev));
  if (ev.kind === "Signature") return cat(u32(1), ev.from, ev.txSig, ev.sig);
  if (ev.kind === "Timestamp") return cat(u32(2), ev.from, date(ev.dt), ev.sig);
  if (ev.kind === "Thread") return cat(u32(3), ev.from, str(ev.topic), str(ev.msg), ev.lastId, ev.sig); // [LOOMI]
  throw new Error("unknown event");
}
export const entryBytes = (e) => cat(u64(e.numHashes), e.id, vec(e.events, eventBytes));
export function requestBytes(r) {
  if (r.kind === "Transaction") return cat(u32(0), transactionBytes(r.tr));
  if (r.kind === "GetBalance") return cat(u32(1), r.key);
  if (r.kind === "GetId") return cat(u32(2), u8(r.isLast ? 1 : 0));
  throw new Error("unknown request");
}
export function responseBytes(r) {
  if (r.kind === "Balance") return cat(u32(0), r.key, r.val === undefined ? u8(0) : cat(u8(1), i64(r.val)));
  if (r.kind === "Entries") return cat(u32(1), vec(r.entries, entryBytes));
  if (r.kind === "Id") return cat(u32(2), r.id, u8(r.isLast ? 1 : 0));
  throw new Error("unknown response");
}

// ---- read ----
export class Reader {
  constructor(bytes) { this.b = bytes; this.i = 0; this.v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength); }
  take(n) { if (this.i + n > this.b.length) throw new Error("ran out of bytes"); const s = this.b.slice(this.i, this.i + n); this.i += n; return s; }
  u8() { return this.take(1)[0]; }
  u32() { const at = this.i; this.take(4); return this.v.getUint32(at, true); }
  int(signed) { const at = this.i; this.take(8); const n = Number(signed ? this.v.getBigInt64(at, true) : this.v.getBigUint64(at, true)); if (!Number.isSafeInteger(n)) throw new Error("number too big"); return n; }
  bool() { const n = this.u8(); if (n > 1) throw new Error("bad bool"); return n === 1; }
  str() { return new TextDecoder("utf-8", { fatal: true }).decode(this.take(this.int())); }
  date() { const d = new Date(this.str()); if (isNaN(d)) throw new Error("bad date"); return d; }
  vec(f) { const n = this.int(), out = []; for (let i = 0; i < n; i++) out.push(f()); return out; }
  cond() { const k = this.u32(); if (k === 0) return Timestamp(this.date()); if (k === 1) return Signature(this.take(32)); throw new Error("bad condition"); }
  payment() { return { tokens: this.int(true), to: this.take(32) }; }
  plan() {
    const k = this.u32(), side = () => ({ cond: this.cond(), payment: this.payment() });
    if (k === 0) return { kind: "Pay", payment: this.payment() };
    if (k === 1) return { kind: "After", ...side() };
    if (k === 2) return { kind: "Race", a: side(), b: side() };
    throw new Error("bad plan");
  }
  transaction() { return { kind: "Transaction", from: this.take(32), plan: this.plan(), tokens: this.int(true), lastId: this.take(32), sig: this.take(64) }; }
  event() {
    const k = this.u32();
    if (k === 0) return this.transaction();
    if (k === 1) return { kind: "Signature", from: this.take(32), txSig: this.take(64), sig: this.take(64) };
    if (k === 2) return { kind: "Timestamp", from: this.take(32), dt: this.date(), sig: this.take(64) };
    if (k === 3) return { kind: "Thread", from: this.take(32), topic: this.str(), msg: this.str(), lastId: this.take(32), sig: this.take(64) };
    throw new Error("bad event");
  }
  entry() { return { numHashes: this.int(), id: this.take(32), events: this.vec(() => this.event()) }; }
  request() {
    const k = this.u32();
    if (k === 0) return { kind: "Transaction", tr: this.transaction() };
    if (k === 1) return { kind: "GetBalance", key: this.take(32) };
    if (k === 2) return { kind: "GetId", isLast: this.bool() };
    throw new Error("bad request");
  }
  response() {
    const k = this.u32();
    if (k === 0) return { kind: "Balance", key: this.take(32), val: this.bool() ? this.int(true) : undefined };
    if (k === 1) return { kind: "Entries", entries: this.vec(() => this.entry()) };
    if (k === 2) return { kind: "Id", id: this.take(32), isLast: this.bool() };
    throw new Error("bad response");
  }
}
