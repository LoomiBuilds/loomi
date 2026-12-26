"""Reference port of Solana's first Proof of History code (Feb 14 2018, commit d23fda1, src/tick.rs).

Original Rust:
    let mut hash = seed;
    let mut hasher = DefaultHasher::new();   // SipHash-1-3, keys (0, 0)
    for _ in 0..n { hash.hash(&mut hasher); hash = hasher.finish(); }

The SAME hasher keeps absorbing every hash (it is never reset), and finish() does not
consume state, so tick i = SipHash13(0,0, le64(h0) || le64(h1) || ... || le64(h_{i-1})).
"""
import json, sys

M = (1 << 64) - 1
rotl = lambda x, b: ((x << b) | (x >> (64 - b))) & M


class Sip:
    def __init__(self, k0=0, k1=0, c=1, d=3):
        self.c, self.d = c, d
        self.v = [k0 ^ 0x736F6D6570736575, k1 ^ 0x646F72616E646F6D, k0 ^ 0x6C7967656E657261, k1 ^ 0x7465646279746573]
        self.buf = b""
        self.length = 0

    def _round(self, v):
        v[0] = (v[0] + v[1]) & M; v[1] = rotl(v[1], 13); v[1] ^= v[0]; v[0] = rotl(v[0], 32)
        v[2] = (v[2] + v[3]) & M; v[3] = rotl(v[3], 16); v[3] ^= v[2]
        v[0] = (v[0] + v[3]) & M; v[3] = rotl(v[3], 21); v[3] ^= v[0]
        v[2] = (v[2] + v[1]) & M; v[1] = rotl(v[1], 17); v[1] ^= v[2]; v[2] = rotl(v[2], 32)

    def _block(self, v, m):
        v[3] ^= m
        for _ in range(self.c):
            self._round(v)
        v[0] ^= m

    def write(self, data: bytes):
        self.length += len(data)
        data = self.buf + data
        n = len(data) // 8 * 8
        for i in range(0, n, 8):
            self._block(self.v, int.from_bytes(data[i:i + 8], "little"))
        self.buf = data[n:]

    def finish(self):
        v = list(self.v)
        b = ((self.length & 0xFF) << 56) | int.from_bytes(self.buf.ljust(8, b"\0")[:8], "little")
        self._block(v, b)
        v[2] ^= 0xFF
        for _ in range(self.d):
            self._round(v)
        return v[0] ^ v[1] ^ v[2] ^ v[3]


def check_official_vectors():
    # official SipHash-2-4 vectors: key 00..0f, message 00,01,02,... (first entries of vectors.h)
    k0 = int.from_bytes(bytes(range(8)), "little"); k1 = int.from_bytes(bytes(range(8, 16)), "little")
    expected = {0: 0x726FDB47DD0E0E31, 1: 0x74F839C593DC67FD, 8: 0x93F5F5799A932462, 15: 0xA129CA6149BE45E5}
    for n, want in expected.items():
        s = Sip(k0, k1, 2, 4); s.write(bytes(range(n)))
        got = s.finish()
        assert got == want, (n, hex(got), hex(want))
    # streaming in odd pieces must equal one-shot
    s1 = Sip(k0, k1, 2, 4); s1.write(bytes(range(15)))
    s2 = Sip(k0, k1, 2, 4); [s2.write(bytes([i])) for i in range(15)]
    assert s1.finish() == s2.finish()
    return True


def tick(seed, n):
    h = seed; s = Sip()
    for _ in range(n):
        s.write(h.to_bytes(8, "little"))
        h = s.finish()
    return h


def verify(t_hash, t_n, seed):
    return t_hash == tick(seed, t_n)


if __name__ == "__main__":
    print("official SipHash vectors pass:", check_official_vectors())
    # the original doc-tests from tick.rs
    assert tick(0, 0) == 0 and verify(tick(0, 0), 0, 0) and not verify(tick(0, 0), 0, 1)
    assert verify(tick(0, 1), 1, 0) and not verify(tick(0, 1), 1, 1)
    print("original tick.rs doc-tests pass")
    ref = {str(n): format(tick(0, n), "016x") for n in (1, 2, 3, 10, 100, 1000)}
    print(json.dumps(ref, indent=1))
    json.dump(ref, open(sys.argv[1] if len(sys.argv) > 1 else "poh_ref.json", "w"))
