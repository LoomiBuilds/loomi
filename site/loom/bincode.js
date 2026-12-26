// Helpers in the style of bincode 1.0, not byte-compatible with the 2018 build (little-endian ints, u32 enum tags, fixed-size arrays as raw bytes).
export const cat = (...parts) => { const n = parts.reduce((s, p) => s + p.length, 0), o = new Uint8Array(n); let i = 0; for (const p of parts) { o.set(p, i); i += p.length; } return o; };
export const eq = (a, b) => a.length === b.length && a.every((x, i) => x === b[i]);
export const i64 = (n) => { const b = new Uint8Array(8); new DataView(b.buffer).setBigInt64(0, BigInt(n), true); return b; };
export const u32 = (n) => { const b = new Uint8Array(4); new DataView(b.buffer).setUint32(0, n, true); return b; };
export const u64 = (n) => { const b = new Uint8Array(8); new DataView(b.buffer).setBigUint64(0, BigInt(n), true); return b; };
export const str = (s) => { const t = new TextEncoder().encode(s); return cat(u64(t.length), t); };
// chrono writes DateTime<Utc> as RFC 3339 text and leaves out zero milliseconds
export const date = (d) => str(d.toISOString().replace(".000Z", "Z"));
