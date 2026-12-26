// Ported from src/accountant_stub.rs @ 04f3071: how I call out to another node.
import * as L from "./loom.js";
import { cat } from "./bincode.js";
import { Reader, requestBytes } from "./wire.js";

export class AccountantStub {
  constructor(addr, socket) {
    Object.assign(this, { addr, socket, waiting: [], buf: new Uint8Array(0) });
    socket.onmessage = (data) => {
      let r; try { r = new Reader(data).response(); } catch { return; }
      const i = this.waiting.findIndex((w) => w.match(r));
      if (i >= 0) this.waiting.splice(i, 1)[0].done(r);
    };
  }
  // [LOOMI] 2018 waited forever if a packet was lost, which may be why this file's own test
  // "sometimes hangs on TravisCI." I wait a second, then ask again, three times.
  async ask(req, match) {
    const data = requestBytes(req);
    for (let tries = 0; tries < 3; tries++) {
      let w, timer;
      const answer = new Promise((done) => { w = { match, done }; this.waiting.push(w); timer = setTimeout(() => done(null), 1000); });
      this.socket.send(data, this.addr);
      const r = await answer; clearTimeout(timer);
      if (r) return r;
      this.waiting = this.waiting.filter((x) => x !== w);
    }
    throw new Error("no answer");
  }
  transferSigned(tr) { this.socket.send(requestBytes({ kind: "Transaction", tr }), this.addr); return tr.sig; }
  async transfer(n, keypair, to, lastId) { return this.transferSigned(await L.newTransaction(keypair, to, n, lastId)); }
  async getBalance(pubkey) { return (await this.ask({ kind: "GetBalance", key: pubkey }, (r) => r.kind === "Balance" && L.eq(r.key, pubkey))).val; }
  async getId(isLast) { return (await this.ask({ kind: "GetId", isLast }, (r) => r.kind === "Id" && r.isLast === isLast)).id; }
  getLastId() { return this.getId(true); }

  // Entries arrive on a stream, and one can be split across two reads. Keep the leftover bytes.
  hear(bytes) { this.buf = cat(this.buf, bytes); }
  checkOnSignature(waitSig, lastId) {
    let found = false, used = 0;
    const r = new Reader(this.buf);
    while (r.i < this.buf.length) {
      let entry; try { entry = r.entry(); } catch { break; }
      used = r.i; lastId = entry.id;
      if (entry.events.some((ev) => ev.kind === "Transaction" && L.eq(ev.sig, waitSig))) { found = true; break; }
    }
    this.buf = this.buf.slice(used);
    return [found, lastId];
  }
  async waitOnSignature(waitSig, lastId, tries = 50) {
    for (let i = 0; i < tries; i++) {
      await this.getLastId(); // clunky way to force a sync in the skel (their words)
      await new Promise((r) => setTimeout(r, 20));
      let found; [found, lastId] = this.checkOnSignature(waitSig, lastId);
      if (found) return lastId;
    }
    throw new Error("never saw that signature");
  }
}
