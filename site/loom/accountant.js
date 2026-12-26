// Ported from src/mint.rs, historian.rs and accountant.rs @ 04f3071.
// 2018 used threads and channels; a browser has one thread, so the historian records right away.
// Anything new is marked [LOOMI].
import * as L from "./loom.js";
import * as P from "./plan.js";

// ---- mint.rs ----
export class Mint {
  static async new(tokens) { const m = new Mint(); m.keypair = await L.newKeyPair(); m.pubkey = m.keypair.pubkey; m.tokens = tokens; return m; }
  seed() { return L.hash(this.keypair.pkcs8); }
  async createEvents() { return [await L.newTransaction(this.keypair, this.pubkey, this.tokens, this.seed())]; }
  async createEntries() {
    const e0 = L.createEntry(this.seed(), 0, []);
    return [e0, L.createEntry(e0.id, 0, await this.createEvents())];
  }
}

// ---- historian.rs ----
export class Historian {
  constructor(startHash) { this.recorder = new L.Recorder(startHash); this.signatures = new Set(); }
  reserveSignature(sig) { const k = L.toHex(sig); if (this.signatures.has(k)) return false; this.signatures.add(k); return true; }
  send(event) { this.recorder.push(event); return this.recorder.recordEntry(); }
  tick(n = 1) { for (let i = 0; i < n; i++) this.recorder.hash(); return this.recorder.recordEntry(); }
}

// ---- accountant.rs ----
export class AccountingError extends Error { constructor(kind) { super(kind); this.kind = kind; } }
const fail = (kind) => { throw new AccountingError(kind); };

export class Accountant {
  static async new(mint) { return Accountant.newFromEntries(await mint.createEntries()); }
  static newFromEntries(entries) {
    const acc = new Accountant();
    const [entry0, entry1, ...rest] = entries;
    acc.firstId = entry0.id;
    // [LOOMI] 2018 restarted the clock from entry0.id, so new entries didn't chain onto the ones
    // already in the ledger. Pick up from the last entry instead.
    acc.historian = new Historian(entries.at(-1).id);
    acc.genesis = entries;
    acc.balances = new Map(); acc.pending = new Map(); acc.timeSources = new Set(); acc.lastTime = new Date(0);
    acc.processVerifiedEvent(entry1.events[0], true); // the mint's deposit
    for (const e of rest) for (const ev of e.events) acc.processVerifiedEvent(ev, false);
    return acc;
  }
  get ledger() { return [...this.genesis, ...this.historian.recorder.entries]; }
  getBalance(pubkey) { return this.balances.get(L.toHex(pubkey)); }
  credit(pubkey, n) { const k = L.toHex(pubkey); this.balances.set(k, (this.balances.get(k) || 0) + n); }
  complete(plan) { this.credit(plan.payment.to, plan.payment.tokens); }
  verifyTransaction(tr) { return L.eventVerify(tr); }

  async processTransaction(tr) {
    if (!(await this.verifyTransaction(tr))) fail("InvalidTransfer");
    if ((this.getBalance(tr.from) || 0) < tr.tokens) fail("InsufficientFunds");
    this.processVerifiedTransaction(tr, false);
    return this.historian.send(tr);
  }
  processVerifiedTransaction(tr, allowDeposits) {
    if (!this.historian.reserveSignature(tr.sig)) fail("InvalidTransferSignature");
    const isDeposit = allowDeposits && tr.plan.kind === "Pay" && L.eq(tr.from, tr.plan.payment.to);
    if (!isDeposit && this.getBalance(tr.from) !== undefined) this.credit(tr.from, -tr.tokens);
    const plan = P.applyWitness(tr.plan, P.Timestamp(this.lastTime));
    if (P.isComplete(plan)) this.complete(plan); else this.pending.set(L.toHex(tr.sig), plan);
  }
  processVerifiedSig(from, txSig) {
    const k = L.toHex(txSig); if (!this.pending.has(k)) return;
    const plan = P.applyWitness(this.pending.get(k), P.Signature(from));
    if (P.isComplete(plan)) { this.complete(plan); this.pending.delete(k); } else this.pending.set(k, plan);
  }
  processVerifiedTimestamp(from, dt) {
    const who = L.toHex(from);
    if (+this.lastTime === 0) this.timeSources.add(who); // the first clock we hear from is trusted
    if (!this.timeSources.has(who)) return;
    if (dt > this.lastTime) this.lastTime = dt;
    for (const [k, p] of [...this.pending]) {
      const plan = P.applyWitness(p, P.Timestamp(this.lastTime));
      if (P.isComplete(plan)) { this.complete(plan); this.pending.delete(k); }
    }
  }
  processVerifiedEvent(ev, allowDeposits) {
    if (ev.kind === "Transaction") this.processVerifiedTransaction(ev, allowDeposits);
    else if (ev.kind === "Signature") this.processVerifiedSig(ev.from, ev.txSig);
    else if (ev.kind === "Timestamp") this.processVerifiedTimestamp(ev.from, ev.dt);
  }
  // [LOOMI] 2018 had no public way to submit these two events, so a promise could be made but not kept or cancelled.
  async processEvent(ev) {
    if (ev.kind === "Transaction") return this.processTransaction(ev);
    if (!(await L.eventVerify(ev))) fail("InvalidEvent");
    this.processVerifiedEvent(ev, false);
    return this.historian.send(ev);
  }
  async transfer(n, keypair, to, lastId) { const tr = await L.newTransaction(keypair, to, n, lastId); await this.processTransaction(tr); return tr.sig; }
  async transferOnDate(n, keypair, to, dt, lastId) { const tr = await L.newTransactionOnDate(keypair, to, dt, n, lastId); await this.processTransaction(tr); return tr.sig; }
}
