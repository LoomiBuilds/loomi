// Ported from src/accountant_skel.rs @ 04f3071: hears requests, answers them, and
// streams every new ledger entry to whoever is listening.
import { Reader, responseBytes, entryBytes } from "./wire.js";
import { allocate, recycle, receiver, responder } from "./streamer.js";

export class AccountantSkel {
  constructor(acc, writer = () => {}) { this.acc = acc; this.lastId = acc.firstId; this.writer = writer; this.subscribers = new Set(); this.sent = 0; this.errors = []; }

  sync() {
    const entries = this.acc.historian.recorder.entries;
    for (; this.sent < entries.length; this.sent++) {
      const entry = entries[this.sent]; this.lastId = entry.id; this.writer(entry);
      const buf = entryBytes(entry);
      for (const s of [...this.subscribers]) { try { s(buf); } catch { this.subscribers.delete(s); } }
    }
    return this.lastId;
  }

  async processRequest(msg) {
    if (msg.kind === "Transaction") {
      try { await this.acc.processTransaction(msg.tr); } catch (e) { if (!e.kind) throw e; this.errors.push(e.kind); }
      return null;
    }
    if (msg.kind === "GetBalance") return { kind: "Balance", key: msg.key, val: this.acc.getBalance(msg.key) };
    return { kind: "Id", id: msg.isLast ? this.sync() : this.acc.firstId, isLast: msg.isLast };
  }

  async process(msgs, respond, packetRecycler, responseRecycler) {
    const rsps = allocate(responseRecycler);
    for (const p of msgs.packets) {
      let req;
      // [LOOMI] In 2018 one unreadable packet dropped the whole batch, including everyone
      // else's requests. Now only the unreadable one is dropped.
      try { req = new Reader(p.data.subarray(0, p.meta.size)).request(); } catch { this.errors.push("Unreadable"); continue; }
      const resp = await this.processRequest(req);
      if (resp) { const data = responseBytes(resp); rsps.packets.push({ data, meta: { size: data.length, addr: p.meta.addr } }); }
    }
    respond(rsps); recycle(packetRecycler, msgs);
  }

  serve(socket, exit = { done: false }, packetSize) {
    const packets = [], responses = [], respond = responder(socket, exit, responses);
    let line = Promise.resolve(); // one batch at a time, in order
    receiver(socket, exit, packets, (msgs) => { line = line.then(() => this.process(msgs, respond, packets, responses)).catch((e) => this.errors.push(String(e))); }, packetSize);
    return exit;
  }
  subscribe(fn) { this.subscribers.add(fn); return () => this.subscribers.delete(fn); }
}
