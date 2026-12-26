// Solana's first Proof of History code, Feb 14 2018 (commit d23fda1, src/tick.rs, crate "loomination"),
// ported line for line. Rust's DefaultHasher = SipHash-1-3 with keys (0,0). The hasher is never reset,
// so every tick absorbs the previous hash, exactly like the original loop.
const M = (1n << 64n) - 1n;
const rotl = (x, b) => ((x << b) | (x >> (64n - b))) & M;

export class Sip13 {
  constructor() {
    this.v = [0x736f6d6570736575n, 0x646f72616e646f6dn, 0x6c7967656e657261n, 0x7465646279746573n];
    this.len = 0n;
  }
  static round(v) {
    v[0] = (v[0] + v[1]) & M; v[1] = rotl(v[1], 13n); v[1] ^= v[0]; v[0] = rotl(v[0], 32n);
    v[2] = (v[2] + v[3]) & M; v[3] = rotl(v[3], 16n); v[3] ^= v[2];
    v[0] = (v[0] + v[3]) & M; v[3] = rotl(v[3], 21n); v[3] ^= v[0];
    v[2] = (v[2] + v[1]) & M; v[1] = rotl(v[1], 17n); v[1] ^= v[2]; v[2] = rotl(v[2], 32n);
  }
  // write one little-endian u64 (Rust: hash.hash(&mut hasher) on a u64)
  writeU64(m) {
    const v = this.v;
    v[3] ^= m; Sip13.round(v); v[0] ^= m;
    this.len += 8n;
  }
  finish() {
    const v = [...this.v];
    const b = (this.len & 0xffn) << 56n; // no leftover bytes: we only ever write whole u64s
    v[3] ^= b; Sip13.round(v); v[0] ^= b;
    v[2] ^= 0xffn; Sip13.round(v); Sip13.round(v); Sip13.round(v);
    return v[0] ^ v[1] ^ v[2] ^ v[3];
  }
}

// Tick::new(seed, n)
export function tick(seed, n) {
  let hash = BigInt(seed);
  const hasher = new Sip13();
  for (let i = 0; i < n; i++) { hasher.writeU64(hash); hash = hasher.finish(); }
  return { hash, n };
}

// Tick::verify
export const verify = (t, seed) => t.hash === tick(seed, t.n).hash;

// A running clock: keeps one hasher alive and ticks forever, like the original loop with n = infinity.
export class Clock {
  constructor(seed = 0n) { this.hash = BigInt(seed); this.n = 0; this.hasher = new Sip13(); }
  step(k = 1) { for (let i = 0; i < k; i++) { this.hasher.writeU64(this.hash); this.hash = this.hasher.finish(); this.n++; } return this; }
  hex() { return this.hash.toString(16).padStart(16, "0"); }
}
