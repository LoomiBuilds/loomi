//! The browser_math crate is the arithmetic a wallet needs, written in JavaScript.
//!
//! Somebody who opens a page has nothing of this project on their computer, and should not have to
//! hand their keys to a machine that has it. So the page does its own arithmetic. This is all of
//! it, with no library: the hashes SHA-256 and SHA-512 (FIPS 180-4), the curve that open keys live
//! on (Ed25519, RFC 8032), and the group made from it that hidden coins live in (Ristretto, RFC
//! 9496). The formulas for adding points are the ones by Hisil, Wong, Carter and Dawson (2008).
//! Many points at once are added up with the method of Straus (1964).
//!
//! It is kept here as text. The tests give it to node and compare every answer with the one from
//! the Rust code, which is the only reason to believe in it. Two things to know: JavaScript's big
//! numbers take longer for some values than for others, so a program that shares the processor
//! could learn something about a key by watching the clock. And no expert has looked at it.

pub const SCRIPT: &str = r###"
// Bytes and numbers. Whatever has more than one byte is written with the smallest first.
const cat = (...parts) => {
    const all = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
    parts.reduce((at, part) => (all.set(part, at), at + part.length), 0);
    return all;
};
const words = (text) => new TextEncoder().encode(text);
const PAIRS = Array.from({ length: 256 }, (_, i) => i.toString(16).padStart(2, '0'));
const hex = (bytes) => Array.from(bytes, (byte) => PAIRS[byte]).join('');
const unhex = (text) => {
    if (text.length % 2 || !/^[0-9a-f]*$/.test(text)) throw new Error('these are not bytes');
    return Uint8Array.from({ length: text.length / 2 }, (_, i) => parseInt(text.slice(2 * i, 2 * i + 2), 16));
};
const toNumber = (bytes) => BigInt('0x' + (hex(Uint8Array.from(bytes).reverse()) || '0'));
const toBytes = (number, length) => unhex(number.toString(16).padStart(2 * length, '0')).reverse();
const same = (a, b) => a.length === b.length && a.every((byte, i) => byte === b[i]);
const randomBytes = (length) => crypto.getRandomValues(new Uint8Array(length));
// Every number below this one is equally likely.
const randomBelow = (end) => {
    const limit = 2 ** 48 - 2 ** 48 % end;
    for (;;) {
        const drawn = Number(toNumber(randomBytes(6)));
        if (drawn < limit) return drawn % end;
    }
};

// The hashes start from the roots of the first primes, so there is no list to mistype.
const primes = [];
for (let n = 2; primes.length < 80; n++) if (primes.every((prime) => n % prime)) primes.push(n);
const root = (number, power) => {
    let found = 0n;
    for (let bit = 1n << 70n; bit; bit >>= 1n) if ((found | bit) ** power <= number) found |= bit;
    return BigInt.asUintN(64, found);
};
const ROUNDS = primes.map((prime) => root(BigInt(prime) << 192n, 3n));
const STARTS = primes.slice(0, 8).map((prime) => root(BigInt(prime) << 128n, 2n));
const upper = (number) => Number(number >> 32n) | 0;
const [SHORT_ROUNDS, SHORT_STARTS] = [ROUNDS.slice(0, 64).map(upper), STARTS.map(upper)];

// A one, then zeros, then how many bits there were, so that it fills whole blocks.
const pad = (bytes, block, tail) => {
    const all = new Uint8Array(Math.ceil((bytes.length + 1 + tail) / block) * block);
    all.set(bytes);
    all[bytes.length] = 128;
    new DataView(all.buffer).setBigUint64(all.length - 8, 8n * BigInt(bytes.length));
    return new DataView(all.buffer);
};

// Stir one block into the state. The block is in the first 16 places of w, and the rest is room to work in.
const turn32 = (x, n) => x >>> n | x << 32 - n;
const stir = (state, w) => {
    for (let i = 16; i < 64; i++) {
        const x = w[i - 15], y = w[i - 2];
        w[i] = w[i - 16] + w[i - 7] + (turn32(x, 7) ^ turn32(x, 18) ^ x >>> 3) + (turn32(y, 17) ^ turn32(y, 19) ^ y >>> 10);
    }
    let a = state[0], b = state[1], c = state[2], d = state[3], e = state[4], f = state[5], g = state[6], h = state[7];
    for (let i = 0; i < 64; i++) {
        const one = h + (turn32(e, 6) ^ turn32(e, 11) ^ turn32(e, 25)) + (e & f ^ ~e & g) + SHORT_ROUNDS[i] + w[i] | 0;
        const two = (turn32(a, 2) ^ turn32(a, 13) ^ turn32(a, 22)) + (a & b ^ a & c ^ b & c) | 0;
        h = g; g = f; f = e; e = d + one | 0; d = c; c = b; b = a; a = one + two | 0;
    }
    state[0] += a; state[1] += b; state[2] += c; state[3] += d; state[4] += e; state[5] += f; state[6] += g; state[7] += h;
};

function sha256(bytes) {
    const [data, state, w] = [pad(bytes, 64, 8), Int32Array.from(SHORT_STARTS), new Int32Array(64)];
    for (let at = 0; at < data.byteLength; at += 64) {
        for (let i = 0; i < 16; i++) w[i] = data.getInt32(at + 4 * i);
        stir(state, w);
    }
    const found = new DataView(new ArrayBuffer(32));
    state.forEach((word, i) => found.setInt32(4 * i, word));
    return new Uint8Array(found.buffer);
}

function sha512(bytes) {
    const [data, state, w, u64] = [pad(bytes, 128, 16), STARTS.slice(), [], (x) => BigInt.asUintN(64, x)];
    for (let at = 0; at < data.byteLength; at += 128) {
        for (let i = 0; i < 16; i++) w[i] = data.getBigUint64(at + 8 * i);
        for (let i = 16; i < 80; i++) {
            // Two copies next to each other, so turning a word around is only a shift.
            const [x, y] = [w[i - 15], w[i - 2]];
            const [xx, yy] = [x | x << 64n, y | y << 64n];
            w[i] = u64(w[i - 16] + w[i - 7] + u64(xx >> 1n ^ xx >> 8n ^ x >> 7n) + u64(yy >> 19n ^ yy >> 61n ^ y >> 6n));
        }
        let [a, b, c, d, e, f, g, h] = state;
        for (let i = 0; i < 80; i++) {
            const [ee, aa] = [e | e << 64n, a | a << 64n];
            const one = h + u64(ee >> 14n ^ ee >> 18n ^ ee >> 41n) + (e & (f ^ g) ^ g) + ROUNDS[i] + w[i];
            const two = u64(aa >> 28n ^ aa >> 34n ^ aa >> 39n) + (a & (b ^ c) ^ b & c);
            h = g; g = f; f = e; e = u64(d + one); d = c; c = b; b = a; a = u64(one + two);
        }
        [a, b, c, d, e, f, g, h].forEach((word, i) => { state[i] = u64(state[i] + word); });
    }
    const found = new DataView(new ArrayBuffer(64));
    state.forEach((word, i) => found.setBigUint64(8 * i, word));
    return new Uint8Array(found.buffer);
}

// The field that points are made of, and the order of the group, which is what secrets count in.
const P = 2n ** 255n - 19n;
const ORDER = 2n ** 252n + 27742317777372353535851937790883648493n;
const mod = (number, size) => { const rest = number % size; return rest < 0n ? rest + size : rest; };
const field = (number) => mod(number, P);
const scalar = (number) => mod(number, ORDER);
const power = (base, times, size) => {
    // Four bits at a time, because nearly every bit of the numbers used here is a one.
    const table = [1n];
    for (let i = 1; i < 16; i++) table.push(table[i - 1] * base % size);
    let found = 1n;
    for (const digit of times.toString(16)) {
        for (let i = 0; i < 4; i++) found = found * found % size;
        found = found * table[parseInt(digit, 16)] % size;
    }
    return found;
};
const invert = (number) => power(scalar(number), ORDER - 2n, ORDER);
const randomScalar = () => toNumber(randomBytes(64)) % ORDER;
const hashScalar = (label, ...parts) => toNumber(sha512(cat(words(label), ...parts))) % ORDER;

// In this field a number is negative if it is odd. That is only a name, to have one of each pair.
const abs = (number) => { const found = field(number); return found & 1n ? P - found : found; };
const D = field(-121665n * power(121666n, P - 2n, P));
const ROOT_M1 = abs(power(2n, (P - 1n) / 4n, P));
// RFC 9496 fixes which of the two roots these are.
const ROOT_AD_1 = 25063068953384623474111414158702152701244531502492656460079210482610430750235n;
const INVERSE_ROOT_A_D = 54469307008909316920995813868745141605393597292927456921205312896311721017578n;
// The root of u / v. If it has none, the root of that times ROOT_M1, and false.
const rootOf = (u, v) => {
    const v3 = v * v % P * v % P;
    let found = u * v3 % P * power(field(u * v3 % P * v3 % P * v), (P - 5n) / 8n, P) % P;
    const [check, whole] = [field(v * found % P * found), field(u)];
    const [good, flipped] = [check === whole, check === field(-whole)];
    if (flipped || check === field(-whole * ROOT_M1)) found = found * ROOT_M1 % P;
    return [good || flipped, abs(found)];
};

// A point is X, Y, Z and T, where the place on the curve is X/Z and Y/Z, and T is X*Y/Z.
const NOTHING = [0n, 1n, 1n, 0n];
const minus = ([x, y, z, t]) => [-x, y, z, -t];
const twice = ([x, y, z]) => {
    const [a, b, c] = [x * x % P, y * y % P, 2n * z * z];
    const [e, g, h] = [(x + y) * (x + y) - a - b, b - a, -a - b];
    const [ee, f] = [e % P, (g - c) % P];
    return [ee * f % P, g * h % P, f * g % P, ee * h % P];
};
// What an addition needs of the second point. Tables hold it like this.
const ready = ([x, y, z, t]) => [y - x, y + x, 2n * D * t % P, 2n * z];
const addReady = ([x, y, z, t], [less, more, t2, z2], negative) => {
    const a = (y - x) * (negative ? more : less) % P;
    const b = (y + x) * (negative ? less : more) % P;
    const [c, d] = [negative ? -t * t2 % P : t * t2 % P, z * z2 % P];
    const [e, f, g, h] = [b - a, d - c, d + c, b + a];
    return [e * f % P, g * h % P, f * g % P, e * h % P];
};
const add = (a, b) => addReady(a, ready(b));

// 1 to 8 times a point. It is kept, because the same points come up again.
const tables = new WeakMap();
const tableOf = (point) => {
    if (!tables.has(point)) {
        const [table, one] = [[], ready(point)];
        for (let i = 0, next = point; i < 8; i++, next = addReady(next, one)) table.push(ready(next));
        tables.set(point, table);
    }
    return tables.get(point);
};
// A number written in digits from -7 to 8, smallest first, and whether all of it is negative.
const digitsOf = (number) => {
    let [whole, carry] = [scalar(number), 0];
    const negative = 2n * whole > ORDER;
    if (negative) whole = ORDER - whole;
    const digits = Array.from(whole.toString(16)).reverse().map((letter) => {
        const digit = parseInt(letter, 16) + carry;
        carry = digit > 8 ? 1 : 0;
        return negative ? 16 * carry - digit : digit - 16 * carry;
    });
    return carry ? [...digits, negative ? -1 : 1] : digits;
};
const addDigit = (sum, table, digit) => digit ? addReady(sum, table[Math.abs(digit) - 1], digit < 0) : sum;

// Add up points, each as often as the number next to it says.
const sumOf = (...terms) => {
    const jobs = terms.map(([number, point]) => [digitsOf(number), tableOf(point)]);
    let sum = NOTHING;
    for (let i = Math.max(...jobs.map(([digits]) => digits.length)) - 1; i >= 0; i--) {
        if (sum !== NOTHING) sum = twice(twice(twice(twice(sum))));
        for (const [digits, table] of jobs) sum = addDigit(sum, table, digits[i]);
    }
    return sum;
};
// For a point that is used all the time, a table for every digit saves all the doubling.
const often = (point) => {
    let rows = null;
    return (number) => {
        if (!rows) {
            rows = [];
            for (let i = 0, base = point; i < 64; i++, base = twice(twice(twice(twice(base))))) rows.push(tableOf(base));
        }
        return digitsOf(number).reduce((sum, digit, i) => addDigit(sum, rows[i], digit), NOTHING);
    };
};

// Ristretto, RFC 9496. Each member of the group has exactly one way to be written, in 32 bytes.
const encode = ([x, y, z, t]) => {
    const [u1, u2] = [(z + y) * (z - y) % P, x * y % P];
    const inverse = rootOf(1n, field(u1 * u2 % P * u2))[1];
    const [d1, d2] = [inverse * u1 % P, inverse * u2 % P];
    const inverseZ = d1 * d2 % P * t % P;
    const turned = field(t * inverseZ) & 1n;
    const ix = turned ? y * ROOT_M1 % P : x;
    let iy = turned ? x * ROOT_M1 % P : y;
    if (field(ix * inverseZ) & 1n) iy = -iy;
    return toBytes(abs((turned ? d1 * INVERSE_ROOT_A_D % P : d2) * (z - iy)), 32);
};
// Nothing if these bytes aren't a point, or are written in any other way than the right one.
const decode = (bytes) => {
    const s = toNumber(bytes);
    if (bytes.length !== 32 || s >= P || s & 1n) return null;
    const [u1, u2] = [field(1n - s * s), field(1n + s * s)];
    const v = field(-D * u1 % P * u1 - u2 * u2);
    const [good, inverse] = rootOf(1n, field(v * u2 % P * u2));
    const [dx, x] = [inverse * u2 % P, abs(2n * s * inverse % P * u2)];
    const y = field(u1 * inverse % P * dx % P * v);
    const t = field(x * y);
    return good && !(t & 1n) && y ? [x, y, 1n, t] : null;
};
const equal = ([x1, y1], [x2, y2]) => field(x1 * y2 - y1 * x2) === 0n || field(y1 * y2 - x1 * x2) === 0n;
// A point that nobody knows anything about: it comes out of a hash.
const elligator = (t) => {
    const r = field(ROOT_M1 * t % P * t);
    const [u, v] = [field((r + 1n) * (1n - D * D)), field((-1n - r * D) * (r + D))];
    const [square, first] = rootOf(u, v);
    const s = square ? first : field(-abs(first * t));
    const n = field((square ? -1n : r) * (r - 1n) % P * (D - 1n) % P * (D - 1n) - v);
    const [w0, w1, w2, w3] = [2n * s * v % P, n * ROOT_AD_1 % P, 1n - s * s % P, 1n + s * s % P];
    return [w0 * w3 % P, w2 * w1 % P, w1 * w3 % P, w0 * w2 % P];
};
const hashPoint = (label, ...parts) => {
    const wide = sha512(cat(words(label), ...parts));
    const [a, b] = [wide.slice(0, 32), wide.slice(32)].map((half) => field(BigInt.asUintN(255, toNumber(half))));
    return add(elligator(a), elligator(b));
};

// The point everything starts from: its y is 4/5. And a second one, for hiding amounts.
const Y = field(4n * power(5n, P - 2n, P));
const X = rootOf(field(Y * Y - 1n), field(D * Y % P * Y + 1n))[1];
const BASE = [X, Y, 1n, field(X * Y)];
const HIDING = hashPoint('loomi pedersen blinding base', encode(BASE));
const [timesBase, timesHiding] = [often(BASE), often(HIDING)];

// Ordinary keys and signatures, RFC 8032.
const encodeOpen = ([x, y, z]) => {
    const inverse = power(field(z), P - 2n, P);
    return toBytes(field(y * inverse) | (field(x * inverse) & 1n) << 255n, 32);
};
const openKey = (secret) => {
    const wide = sha512(secret);
    const number = BigInt.asUintN(254, toNumber(wide.slice(0, 32))) >> 3n << 3n | 1n << 254n;
    const pub = encodeOpen(timesBase(number));
    const sign = (message) => {
        const nonce = toNumber(sha512(cat(wide.slice(32), message))) % ORDER;
        const start = encodeOpen(timesBase(nonce));
        const challenge = toNumber(sha512(cat(start, pub, message)));
        return cat(start, toBytes(scalar(nonce + challenge * number), 32));
    };
    return { pub, sign };
};
"###;
