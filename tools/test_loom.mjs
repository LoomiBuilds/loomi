// The 2018 Rust tests (entry.rs, ledger.rs, transaction.rs), ported, plus Loomi's own.
import { createHash } from "node:crypto";
import { sha256, toHex } from "../site/loom/sha256.js";
import * as L from "../site/loom/loom.js";
let fails = 0;
const ok = (c, name) => { console.log((c ? "PASS " : "FAIL ") + name); if (!c) fails++; };

// sha256 vs node's OpenSSL
for (const s of ["", "abc", "a".repeat(55), "a".repeat(56), "a".repeat(64), "a".repeat(1000)]) {
  const b = new TextEncoder().encode(s);
  ok(toHex(sha256(b)) === createHash("sha256").update(b).digest("hex"), `sha256 len ${s.length}`);
}
const zero = L.ZERO, one = L.hash(zero);
// entry.rs test_entry_verify
ok(await L.entryVerify(L.newTick(0, zero), zero), "entry: base case");
ok(!(await L.entryVerify(L.newTick(0, zero), one)), "entry: base case, bad");
ok(await L.entryVerify(L.nextTick(zero, 1), zero), "entry: inductive step");
ok(!(await L.entryVerify(L.nextTick(zero, 1), one)), "entry: inductive step, bad");
ok(L.nextTick(zero, 1).numHashes === 1, "entry: test_next_tick");
ok(!L.eq(L.nextTick(zero, 1).id, zero), "entry: test_next_tick id != zero (Greg's 2018-04-16 test)");
// entry.rs test_event_reorder_attack
const kp = await L.newKeyPair();
const tr0 = await L.newTransaction(kp, kp.pubkey, 0, zero), tr1 = await L.newTransaction(kp, kp.pubkey, 1, zero);
const e0 = L.createEntry(zero, 0, [tr0, tr1]);
ok(await L.entryVerify(e0, zero), "entry: two transactions verify");
e0.events = [tr1, tr0];
ok(!(await L.entryVerify(e0, zero)), "entry: reorder attack rejected");
// ledger.rs test_verify_slice
ok(await L.verifySlice([], zero), "ledger: base case");
ok(await L.verifySlice([L.newTick(0, zero)], zero), "ledger: singleton");
ok(!(await L.verifySlice([L.newTick(0, zero)], one)), "ledger: singleton, bad");
ok(await L.verifySlice(L.nextTicks(zero, 0, 2), zero), "ledger: inductive step");
const bad = L.nextTicks(zero, 0, 2); bad[1].id = one;
ok(!(await L.verifySlice(bad, zero)), "ledger: inductive step, bad");
// transaction.rs attacks
const kp1 = await L.newKeyPair(), thief = await L.newKeyPair();
ok(await L.eventVerify(await L.newTransaction(kp, kp.pubkey, 42, zero)), "tx: test_claim");
const t = await L.newTransaction(kp, kp1.pubkey, 42, zero); t.tokens = 1_000_000;
ok(!(await L.eventVerify(t)), "tx: bad signature attack rejected");
const h = await L.newTransaction(kp, kp1.pubkey, 42, zero); h.plan.payment.to = thief.pubkey;
ok(!(await L.eventVerify(h)), "tx: hijack attack rejected");
// [LOOMI] threads
const rec = new L.Recorder(zero);
for (let i = 0; i < 1000; i++) rec.hash();
rec.recordEntry();
const th = await L.newThread(kp, "gm from 2018", rec.lastHash, "gm");
for (let i = 0; i < 37; i++) rec.hash();
rec.push(th); rec.recordEntry();
ok(await L.verifySlice(rec.entries, zero), "loomi: recorder ledger with a thread verifies");
rec.entries[1].events[0].msg = "gn"; // tamper
ok(!(await L.verifySlice(rec.entries, zero)), "loomi: tampered thread rejected");
rec.entries[1].events[0].msg = "gm from 2018"; rec.entries[1].events[0].topic = "idea";
ok(!(await L.verifySlice(rec.entries, zero)), "loomi: changed topic rejected (topic is signed)");
console.log(fails ? `${fails} FAILED` : "ALL PASS");
process.exit(fails ? 1 : 0);
