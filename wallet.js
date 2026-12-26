// Loomi's wallet window: it can look, never touch.
// The key never enters this code. By design there is no private key, seed phrase,
// key generation, signing or sending here, and none should be added. All it knows is one public address.
// It asks a Solana RPC two read-only questions: the balance, and the latest signatures.
const ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
const TIMEOUT_MS = 8000, RECENT = 10;

// base58 text -> bytes, or null if any character is outside the alphabet
function decode58(str) {
  const bytes = []; // little-endian while we work
  for (const ch of str) {
    let carry = ALPHABET.indexOf(ch);
    if (carry < 0) return null;
    for (let i = 0; i < bytes.length; i++) { carry += bytes[i] * 58; bytes[i] = carry & 255; carry >>= 8; }
    while (carry) { bytes.push(carry & 255); carry >>= 8; }
  }
  for (let i = 0; i < str.length && str[i] === "1"; i++) bytes.push(0); // each leading 1 is a zero byte
  return Uint8Array.from(bytes.reverse());
}
const isBase58 = (str, size, maxChars) => typeof str === "string" && str.length >= size && str.length <= maxChars && decode58(str)?.length === size;

/** True only for base58 text that decodes to exactly 32 bytes. */
export function isAddress(str) { return isBase58(str, 32, 44); }

// 1500000000 -> "1.5". Text, because small balances as numbers print like 5e-9.
function toSol(lamports) {
  const s = String(BigInt(lamports)).padStart(10, "0"), frac = s.slice(-9).replace(/0+$/, "");
  return s.slice(0, -9) + (frac && "." + frac);
}

export function createWallet({ address, rpc = "https://api.mainnet-beta.solana.com", ttlMs = 60000, fetchImpl = fetch, now = Date.now } = {}) {
  const set = address !== undefined && address !== null && address !== "";
  // never echo the bad value: someone may have pasted a secret by mistake
  if (set && !isAddress(address)) throw new Error("wallet address is not valid: expected a public Solana address (base58, 32 bytes)");

  let good = null;     // last good { sol, recent, at }
  let failed = false;  // did the latest attempt fail?
  let nextAt = null;   // no new request before this time, after success or failure
  let inflight = null; // the one request everybody shares

  async function call(method, params, signal) {
    const res = await fetchImpl(rpc, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }), signal });
    if (!res.ok) throw new Error("rpc http " + res.status);
    const out = await res.json();
    if (out.error) throw new Error("rpc error");
    return out.result;
  }

  async function load() {
    const ctl = new AbortController();
    let timer;
    const timeout = new Promise((_, reject) => { timer = setTimeout(() => reject(new Error("rpc timeout")), TIMEOUT_MS); });
    try {
      const [balance, sigs] = await Promise.race([timeout, Promise.all([
        call("getBalance", [address, { commitment: "finalized" }], ctl.signal),
        call("getSignaturesForAddress", [address, { limit: RECENT, commitment: "finalized" }], ctl.signal),
      ])]);
      if (!Number.isInteger(balance?.value) || balance.value < 0 || !Array.isArray(sigs)) throw new Error("unexpected rpc answer");
      const recent = sigs.slice(0, RECENT).map((s) => {
        if (!isBase58(s?.signature, 64, 88)) throw new Error("unexpected rpc answer");
        return { signature: s.signature, time: Number.isInteger(s.blockTime) ? new Date(s.blockTime * 1000).toISOString() : null, ok: s.err === null };
      });
      return { sol: toSol(balance.value), recent, at: new Date(now()).toISOString() };
    } finally { clearTimeout(timer); ctl.abort(); } // also drops whichever request is still open
  }

  async function refresh() {
    try { good = await load(); failed = false; } catch { failed = true; }
    nextAt = now() + ttlMs; inflight = null;
  }

  return {
    async get() {
      if (!set) return { set: false };
      if (inflight || nextAt === null || now() >= nextAt) await (inflight ??= refresh());
      // fresh copies, so no caller can change what the next one sees
      return { set: true, address, sol: good?.sol ?? null, recent: (good?.recent ?? []).map((r) => ({ ...r })), at: good?.at ?? null, stale: failed };
    },
  };
}
