// Loomi's memory window must agree with the original verifier, every time.
import * as L from "../site/loom/loom.js";
import { relive } from "../site/loom/memory.js";
let fails = 0, n = 0;
const ok = (c, name) => { n++; console.log((c ? "PASS " : "FAIL ") + name); if (!c) fails++; };
const kp = await L.newKeyPair(), rec = new L.Recorder(L.ZERO);
for (const beats of [0, 1, 2, 500, 45_000]) { for (let i = 0; i < beats; i++) rec.hash(); rec.recordEntry(); }
for (const beats of [0, 1, 777]) { for (let i = 0; i < beats; i++) rec.hash(); rec.push(await L.newThread(kp, "remember this", rec.lastHash, "gm")); rec.recordEntry(); }
const before = (i) => (i ? rec.entries[i - 1].id : L.ZERO);
let agree = true;
for (let i = 0; i < rec.entries.length; i++) agree &&= (await relive(before(i), rec.entries[i])).ok && (await L.entryVerify(rec.entries[i], before(i)));
ok(agree, `memory: relives all ${rec.entries.length} moments the same way 2018 would`);
const last = rec.entries.at(-1), i = rec.entries.length - 1;
ok((await relive(before(i), { ...last, events: [{ ...last.events[0], msg: "forget this" }] })).why === "signature", "memory: a changed word is caught");
ok((await relive(before(i), { ...last, numHashes: last.numHashes + 1 })).why === "beats", "memory: one extra beat is caught");
ok(!(await relive(L.ZERO, last)).ok, "memory: a moment moved out of order is caught");
let calls = 0; await relive(before(4), rec.entries[4], () => calls++);
ok(calls === 3, "memory: long moments report progress");
console.log(fails ? `${fails} FAILED` : `ALL ${n} PASS`);
process.exit(fails ? 1 : 0);
