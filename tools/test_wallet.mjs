// Loomi's wallet window: read-only, calm when the RPC is not. Fake fetch, no network.
import { isAddress, createWallet } from "../wallet.js";
let fails = 0, n = 0;
const ok = (c, name) => { n++; console.log((c ? "PASS " : "FAIL ") + name); if (!c) fails++; };

const ADDR = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"; // the public token program, not anyone's wallet
const SIG = (c) => "1".repeat(63) + c; // 63 zero bytes and one more: a well-formed 64-byte signature
const T0 = Date.UTC(2026, 11, 22);
const throws = (f) => { try { f(); return null; } catch (e) { return e.message; } };

// a pretend RPC: change `lamports`, `sigs` or `mode` between calls
function fake() {
  const f = { lamports: 1_500_000_000, mode: "ok", reqs: [], clock: T0, sigs: [{ signature: SIG("2"), blockTime: 1_700_000_000, err: null }, { signature: SIG("3"), blockTime: null, err: { InstructionError: [0, "Custom"] } }] };
  f.now = () => f.clock;
  f.fetchImpl = async (url, opts) => {
    const b = JSON.parse(opts.body); f.reqs.push({ url, ...b, signal: opts.signal });
    if (f.mode === "down") throw new Error("network down");
    if (f.mode === "hang") return new Promise(() => {}); // ignores the abort signal too
    if (f.mode === "hangBody") return { ok: true, json: () => new Promise(() => {}) };
    if (f.mode === "429") return { ok: false, status: 429, json: async () => ({}) };
    if (f.mode === "html") return { ok: true, json: async () => JSON.parse("<html>") };
    if (f.mode === "rpcError") return { ok: true, json: async () => ({ error: { code: -32005 } }) };
    if (f.mode === "halfDown" && b.method !== "getBalance") throw new Error("half down");
    if (f.mode === "junk") return { ok: true, json: async () => ({ result: { value: "lots" } }) };
    return { ok: true, json: async () => ({ result: b.method === "getBalance" ? { value: f.lamports } : f.sigs }) };
  };
  f.wallet = (more = {}) => createWallet({ address: ADDR, fetchImpl: f.fetchImpl, now: f.now, ...more });
  return f;
}

// ---------- addresses ----------
ok(isAddress(ADDR) && isAddress("So11111111111111111111111111111111111111112") && isAddress("1".repeat(32)), "address: real ones are accepted, leading zeros included");
ok(!isAddress("1".repeat(31)) && !isAddress("1".repeat(33)) && !isAddress(ADDR.slice(0, -1)) && !isAddress(ADDR + "1"), "address: 31 or 33 bytes is refused");
ok(!isAddress("z".repeat(44)), "address: 44 characters that overflow 32 bytes is refused");
ok(["0", "O", "I", "l", " ", "+", "é"].every((c) => !isAddress(c + ADDR.slice(1))) && !isAddress(ADDR + "\n") && !isAddress(" " + ADDR), "address: characters outside base58 are refused");
ok([undefined, null, "", 5, {}, [ADDR]].every((v) => isAddress(v) === false), "address: anything that isn't text is refused");

// ---------- creation ----------
{
  const secretish = "5".repeat(88), msg = throws(() => createWallet({ address: secretish }));
  ok(/address is not valid/.test(msg || "") && throws(() => createWallet({ address: 42 })), "create: a bad address throws a clear message");
  ok(!msg.includes(secretish), "create: the message never repeats what was pasted");
  const f = fake(), out = await Promise.all([undefined, null, ""].map((address) => f.wallet({ address }).get()));
  ok(out.every((o) => JSON.stringify(o) === '{"set":false}') && f.reqs.length === 0, "create: no address means set:false and no requests");
}

// ---------- a good answer ----------
{
  const f = fake(), w = f.wallet(), v = await w.get();
  ok(JSON.stringify(v) === JSON.stringify({ set: true, address: ADDR, sol: "1.5", recent: [{ signature: SIG("2"), time: "2023-11-14T22:13:20.000Z", ok: true }, { signature: SIG("3"), time: null, ok: false }], at: "2026-12-22T00:00:00.000Z", stale: false }), "get: balance, recent and time have the agreed shape");
  const by = Object.fromEntries(f.reqs.map((r) => [r.method, r]));
  ok(f.reqs.length === 2 && f.reqs.every((r) => r.url === "https://api.mainnet-beta.solana.com" && r.params[0] === ADDR && r.params[1].commitment === "finalized") && by.getSignaturesForAddress?.params[1].limit === 10 && !!by.getBalance, "get: asks mainnet exactly two read-only questions, finalized, limit 10");
  v.recent[0].signature = "changed"; v.recent.length = 1; v.sol = "9";
  const again = await w.get();
  ok(again.sol === "1.5" && again.recent.length === 2 && again.recent[0].signature === SIG("2"), "get: a caller can't change the cached copy");
  f.sigs = Array.from({ length: 15 }, () => ({ signature: SIG("4"), blockTime: 1, err: null }));
  ok((await f.wallet().get()).recent.length === 10, "get: never more than 10 recent");
}
{
  const want = { 0: "0", 1: "0.000000001", 5: "0.000000005", 100000000: "0.1", 300000001: "0.300000001", 999999999: "0.999999999", 1000000000: "1", 10000000000: "10", 123456789012: "123.456789012" };
  let bad = [];
  for (const [lamports, sol] of Object.entries(want)) { const f = fake(); f.lamports = Number(lamports); const got = (await f.wallet().get()).sol; if (got !== sol) bad.push(`${lamports} gave ${got}`); }
  ok(!bad.length, "sol: lamports convert exactly, no 5e-9 or 0.30000000000000004 " + bad.join(", "));
}

// ---------- cache and sharing ----------
{
  const f = fake(), w = f.wallet();
  await w.get(); f.lamports = 2_000_000_000; f.clock += 59_999;
  ok((await w.get()).sol === "1.5" && f.reqs.length === 2, "cache: no new request inside ttlMs");
  f.clock += 1;
  ok((await w.get()).sol === "2" && f.reqs.length === 4, "cache: refreshes once ttlMs has passed");
}
{
  const f = fake(), w = f.wallet(), all = await Promise.all(Array.from({ length: 25 }, () => w.get()));
  ok(f.reqs.length === 2 && all.every((v) => v.sol === "1.5"), "sharing: 25 callers at once share one request");
  f.clock += 60_000; f.mode = "down";
  const down = await Promise.all(Array.from({ length: 25 }, () => w.get()));
  ok(f.reqs.length === 4 && down.every((v) => v.stale && v.sol === "1.5"), "sharing: they share a failure too");
}

// ---------- failure ----------
for (const mode of ["down", "429", "html", "rpcError", "halfDown", "junk"]) {
  const f = fake(); f.mode = mode; const v = await f.wallet().get().catch(() => null);
  ok(v && v.set && v.address === ADDR && v.sol === null && v.recent.length === 0 && v.at === null && v.stale === true, `failure: ${mode} with nothing saved gives sol:null, stale:true`);
}
{
  const f = fake(); f.sigs = [{ signature: "<script>", blockTime: 1, err: null }];
  ok((await f.wallet().get()).stale, "failure: a malformed signature is not passed on");
}
{
  const f = fake(), w = f.wallet();
  await w.get(); f.clock += 60_000; f.mode = "down"; const v = await w.get();
  ok(v.stale && v.sol === "1.5" && v.recent.length === 2 && v.at === "2026-12-22T00:00:00.000Z", "failure: keeps the last good value and its original time");
  f.mode = "ok"; f.lamports = 7_000_000_000; f.clock += 59_999; const count = f.reqs.length, wait = await w.get();
  ok(wait.stale && wait.sol === "1.5" && f.reqs.length === count, "backoff: leaves the RPC alone for ttlMs after a failure");
  f.clock += 1; const back = await w.get();
  ok(!back.stale && back.sol === "7", "backoff: recovers on the next try");
}

// ---------- timeout: swap in a timer that fires at once and remembers how long it was asked to wait ----------
for (const mode of ["hang", "hangBody"]) {
  const f = fake(), real = globalThis.setTimeout; let asked = [];
  f.mode = mode;
  globalThis.setTimeout = (fn, ms) => { asked.push(ms); return real(fn, 5); };
  let v; try { v = await f.wallet().get(); } finally { globalThis.setTimeout = real; }
  ok(asked.length === 1 && asked[0] === 8000 && v.stale && v.sol === null && f.reqs.every((r) => r.signal.aborted), `timeout: ${mode} gives up after 8s and aborts the requests`);
}

console.log(fails ? `${fails} FAILED` : `ALL ${n} PASS`);
process.exit(fails ? 1 : 0);
