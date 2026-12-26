// The 2018 tests from plan.rs, mint.rs, historian.rs and accountant.rs, ported, plus Loomi's own.
import * as L from "../site/loom/loom.js";
import * as P from "../site/loom/plan.js";
import { Mint, Accountant, Historian } from "../site/loom/accountant.js";
let fails = 0, n = 0;
const ok = (c, name) => { n++; console.log((c ? "PASS " : "FAIL ") + name); if (!c) fails++; };
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const err = async (f) => { try { await f(); return null; } catch (e) { return e.kind || String(e); } };
const zero = L.ZERO, me = L.hash(zero), you = L.hash(me);

// plan.rs
const dt1 = new Date("2014-11-14T08:09:10Z"), dt2 = new Date("2014-11-14T10:09:08Z");
ok(P.isSatisfied(P.Signature(zero), P.Signature(zero)), "plan: test_signature_satisfied");
ok(!P.isSatisfied(P.Signature(me), P.Signature(you)), "plan: wrong signature not satisfied");
ok(P.isSatisfied(P.Timestamp(dt1), P.Timestamp(dt1)) && P.isSatisfied(P.Timestamp(dt1), P.Timestamp(dt2)) && !P.isSatisfied(P.Timestamp(dt2), P.Timestamp(dt1)), "plan: test_timestamp_satisfied");
ok([P.newPayment(42, you), P.newAuthorizedPayment(me, 42, you), P.newFuturePayment(dt1, 42, you), P.newCancelableFuturePayment(dt1, me, 42, you)].every((p) => P.planVerify(p, 42) && !P.planVerify(p, 41)), "plan: test_verify_plan");
ok(same(P.applyWitness(P.newAuthorizedPayment(me, 42, you), P.Signature(me)), P.newPayment(42, you)), "plan: test_authorized_payment");
ok(same(P.applyWitness(P.newFuturePayment(dt1, 42, you), P.Timestamp(dt1)), P.newPayment(42, you)), "plan: test_future_payment");
const race = P.newCancelableFuturePayment(dt1, me, 42, you);
ok(same(P.applyWitness(race, P.Timestamp(dt1)), P.newPayment(42, you)) && same(P.applyWitness(race, P.Signature(me)), P.newPayment(42, me)), "plan: test_cancelable_future_payment");

// mint.rs
const m = await Mint.new(100), ev = await m.createEvents();
ok(ev.length === 1 && L.eq(ev[0].from, ev[0].plan.payment.to), "mint: test_create_events");
const me2 = await m.createEntries();
ok(await L.verifySlice(me2, me2[0].id), "mint: test_verify_entries");

// historian.rs
const hist = new Historian(zero), sig0 = new Uint8Array(64);
ok(hist.reserveSignature(sig0) && !hist.reserveSignature(sig0), "historian: test_duplicate_event_signature");
hist.tick(0); hist.tick(0); hist.tick(0);
ok(hist.recorder.entries.every((e) => e.numHashes === 0) && await L.verifySlice(hist.recorder.entries, zero), "historian: test_historian");
hist.tick(20);
ok(!L.eq(hist.recorder.lastHash, zero) && await L.verifySlice(hist.recorder.entries, zero), "historian: test_ticking_historian");

// accountant.rs
const bob = await L.newKeyPair();
{ const a = await Mint.new(10_000), acc = await Accountant.new(a);
  await acc.transfer(1000, a.keypair, bob.pubkey, a.seed()); const one = acc.getBalance(bob.pubkey);
  await acc.transfer(500, a.keypair, bob.pubkey, a.seed());
  ok(one === 1000 && acc.getBalance(bob.pubkey) === 1500, "accountant: test_accountant"); }
{ const a = await Mint.new(11_000), acc = await Accountant.new(a);
  await acc.transfer(1000, a.keypair, bob.pubkey, a.seed());
  ok(await err(() => acc.transfer(10_001, a.keypair, bob.pubkey, a.seed())) === "InsufficientFunds" && acc.getBalance(a.pubkey) === 10_000 && acc.getBalance(bob.pubkey) === 1000, "accountant: test_invalid_transfer"); }
{ const a = await Mint.new(1), acc = await Accountant.new(a), tr = await L.newTransaction(a.keypair, bob.pubkey, 1, a.seed());
  tr.plan.payment.tokens = 2; const e1 = await err(() => acc.processTransaction(tr));
  tr.plan.payment.tokens = 0; const e2 = await err(() => acc.processTransaction(tr));
  ok(e1 === "InvalidTransfer" && e2 === "InvalidTransfer", "accountant: test_overspend_attack"); }
{ const a = await Mint.new(10_000), acc = await Accountant.new(a);
  await acc.transfer(500, a.keypair, bob.pubkey, a.seed());
  ok(acc.getBalance(bob.pubkey) === 500, "accountant: test_transfer_to_newb"); }
const now = new Date();
{ const a = await Mint.new(1), acc = await Accountant.new(a);
  await acc.transferOnDate(1, a.keypair, bob.pubkey, now, a.seed());
  const locked = acc.getBalance(a.pubkey) === 0 && acc.getBalance(bob.pubkey) === undefined;
  acc.processVerifiedTimestamp(a.pubkey, now); const paid = acc.getBalance(bob.pubkey) === 1;
  acc.processVerifiedTimestamp(a.pubkey, now);
  ok(locked && paid && acc.getBalance(bob.pubkey) === 1, "accountant: test_transfer_on_date"); }
{ const a = await Mint.new(1), acc = await Accountant.new(a);
  acc.processVerifiedTimestamp(a.pubkey, now); await acc.transferOnDate(1, a.keypair, bob.pubkey, now, a.seed());
  ok(acc.getBalance(a.pubkey) === 0 && acc.getBalance(bob.pubkey) === 1, "accountant: test_transfer_after_date"); }
{ const a = await Mint.new(1), acc = await Accountant.new(a), sig = await acc.transferOnDate(1, a.keypair, bob.pubkey, now, a.seed());
  acc.processVerifiedSig(a.pubkey, sig); const back = acc.getBalance(a.pubkey) === 1 && acc.getBalance(bob.pubkey) === undefined;
  acc.processVerifiedSig(a.pubkey, sig);
  ok(back && acc.getBalance(a.pubkey) === 1, "accountant: test_cancel_transfer"); }

// [LOOMI] negative transfer: show it works against the 2018 check, then that it's closed
{ const a = await Mint.new(1000), thief = await L.newKeyPair(), old = await Accountant.new(a);
  old.verifyTransaction = L.transactionVerify2018;
  await old.transfer(-900, thief, a.pubkey, a.seed()); // the thief starts with no account
  await old.transfer(1, a.keypair, thief.pubkey, a.seed()); // give the thief an account, then try again
  await old.transfer(-90, thief, a.pubkey, a.seed());
  ok(old.getBalance(thief.pubkey) === 91 && old.getBalance(a.pubkey) === 9, "loomi: the 2018 check lets a negative transfer drain someone");
  const acc = await Accountant.new(a);
  ok(await err(() => acc.transfer(-90, thief, a.pubkey, a.seed())) === "InvalidTransfer" && acc.getBalance(a.pubkey) === 1000, "loomi: negative transfer rejected"); }
{ const a = await Mint.new(1000), acc = await Accountant.new(a), tr = await L.newTransaction(a.keypair, bob.pubkey, 10, a.seed());
  await acc.processTransaction(tr);
  ok(await err(() => acc.processTransaction(tr)) === "InvalidTransferSignature" && acc.getBalance(bob.pubkey) === 10, "loomi: replayed transfer rejected"); }
{ const a = await Mint.new(1000), acc = await Accountant.new(a), day = new Date(Date.now() + 86400000);
  const s1 = await acc.transferOnDate(300, a.keypair, bob.pubkey, day, a.seed()), s2 = await acc.transferOnDate(200, a.keypair, bob.pubkey, day, a.seed());
  const thief = await L.newKeyPair(); await acc.processEvent(await L.newSignature(thief, s2)); const held = acc.pending.size === 2;
  await acc.processEvent(await L.newSignature(a.keypair, s2)); await acc.processEvent(await L.newTimestamp(a.keypair, day));
  ok(held && acc.getBalance(bob.pubkey) === 300 && acc.getBalance(a.pubkey) === 700 && !acc.pending.size, "loomi: one promise kept, one cancelled, a stranger can't cancel");
  acc.historian.tick(50);
  const seed = acc.ledger[0].id;
  ok(await L.verifySlice(acc.ledger, seed), "loomi: whole ledger verifies from genesis");
  const cut = acc.ledger.map((e) => ({ ...e, events: e.events.filter((x) => x.kind !== "Timestamp") }));
  ok(!(await L.verifySlice(cut, seed)), "loomi: deleting a timestamp is caught");
  const back = Accountant.newFromEntries(acc.ledger);
  ok(back.getBalance(bob.pubkey) === 300 && back.getBalance(a.pubkey) === 700, "loomi: restart rebuilds the same balances");
  await back.transfer(5, a.keypair, bob.pubkey, a.seed());
  ok(await L.verifySlice(back.ledger, seed), "loomi: ledger still verifies after a restart");
  const old = new Historian(seed); old.send(back.ledger.at(-1).events[0]);
  ok(!(await L.verifySlice([...acc.ledger, ...old.recorder.entries], seed)), "loomi: restarting from entry 0, as 2018 did, breaks the chain"); }
console.log(fails ? `${fails} FAILED` : `ALL ${n} PASS`);
process.exit(fails ? 1 : 0);
