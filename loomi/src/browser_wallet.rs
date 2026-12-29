//! The browser_wallet crate is a wallet in JavaScript, for people who only have a web page.
//!
//! It makes keys, reads which hidden coins are yours, and signs payments, all on the computer of
//! whoever opened the page. What leaves it is a finished payment that any machine can check. The
//! secret never does, and neither does the list of coins that are yours.
//!
//! It is the same wallet as the one in Rust: the same keys from the same secret, the same coins,
//! the same mark on a coin that was spent. The parts are described where they are written in Rust:
//! coin_note, purse, crowd, range_proof (Bulletproofs, 2018), coin_ring (the idea of CLSAG,
//! 2019), balance_proof and ring_payment. Here is only what a wallet has to make. Checking is the
//! work of the machines.
//!
//! The page has to come from somewhere, and whoever sends it could send another one that keeps
//! the secret for itself. Nothing in here can help against that.

use browser_ledger;
use browser_market;
use browser_math;
use browser_voters;
use browser_wish;
use browser_words;

/// All of it. It puts one thing on the page, called loom.
pub fn script() -> String {
    ["'use strict';\n(() => {", browser_math::SCRIPT, &browser_words::script(), SCRIPT, browser_ledger::SCRIPT, browser_voters::SCRIPT,
        browser_wish::SCRIPT, browser_market::SCRIPT, "})();\n"].concat()
}

const SCRIPT: &str = r###"
// How a machine writes things down (this is bincode, version 1).
const u32 = (number) => toBytes(BigInt(number), 4);
const u64 = (number) => toBytes(BigInt.asUintN(64, BigInt(number)), 8);
const sized = (bytes) => cat(u64(bytes.length), bytes);
const text = (label) => sized(words(label));
const list = (items) => cat(u64(items.length), ...items);
const maybe = (item) => item ? cat([1], item) : Uint8Array.of(0);

const MOST = 2n ** 64n - 1n;
const amount = (tokens, most = MOST) => {
    if (typeof tokens !== 'bigint' || tokens <= 0n || tokens > most) throw new Error("this isn't an amount");
    return tokens;
};
// Tokens in the open are counted with a sign, so there is room for half as many.
const openAmount = (tokens) => amount(tokens, MOST >> 1n);

// Addresses. The last four bytes are a check, so a typing mistake is noticed.
const spell = (kind, bytes) => kind + hex(cat(bytes, sha256(cat(words('loomi ' + kind), bytes)).slice(0, 4)));
const unspell = (kind, said, length) => {
    const letters = said.trim();
    if (new RegExp('^' + kind + '[0-9a-f]{' + 2 * (length + 4) + '}$').test(letters)) {
        const bytes = unhex(letters.slice(kind.length, kind.length + 2 * length));
        if (spell(kind, bytes) === letters) return bytes;
    }
    throw new Error("this isn't whole. there is a typing mistake in it, or a part of it is missing");
};
const openAddress = (pub) => spell('open-', pub);
const readOpen = (said) => {
    if (said.trim().startsWith('hidden-')) throw new Error('this is a hidden address, and it can only be paid in secret');
    return unspell('open-', said, 32);
};
const readHidden = (said) => {
    if (said.trim().startsWith('open-')) throw new Error('this is an open address, and everyone would see what is paid to it');
    const bytes = unspell('hidden-', said, 64);
    const address = { view: decode(bytes.slice(0, 32)), spend: decode(bytes.slice(32)) };
    if (!address.view || !address.spend) throw new Error('nobody can own this address');
    return address;
};

// Every payment names its network and the time it was made in, and is too old after a while.
const stamp = (network, turn, period) => cat(u32(Math.floor(turn / period)).reverse(), network, randomBytes(12));

// What everyone can read: money and coins in the open.
const transaction = (key, plan, tokens, stamp) => {
    const signed = cat(sized(key.pub), plan, u64(tokens), sized(stamp));
    return cat(u32(0), signed, sized(key.sign(signed)));
};
const pay = (key, to, tokens, stamp) =>
    transaction(key, cat(u32(0), u64(openAmount(tokens)), sized(to)), tokens, stamp);
const withCoin = (action, coin, ...numbers) => cat(u32(3), u32(action), sized(coin), ...numbers.map(u64));
const sendCoin = (key, coin, to, tokens, stamp) =>
    transaction(key, cat(withCoin(1, coin, amount(tokens)), sized(to)), 0n, stamp);
const buy = (key, coin, brings, least, last, stamp) =>
    transaction(key, withCoin(7, coin, amount(least), last), openAmount(brings), stamp);
const sell = (key, coin, tokens, least, last, stamp) =>
    transaction(key, withCoin(8, coin, amount(tokens), amount(least), last), 0n, stamp);

// A hidden amount: a point for the tokens, plus one for a secret number that covers it.
const hide = (tokens, blinding) => add(timesBase(tokens), timesHiding(blinding));

// A new coin for an address. Only its owner can find it, and see how much is in it.
const newCoin = (address, tokens) => {
    const secret = randomScalar();
    const shared = encode(sumOf([secret, address.view]));
    const key = encode(add(timesBase(hashScalar('loomi one-time address', shared)), address.spend));
    const blinding = hashScalar('loomi coin blinding', shared);
    const note = cat(key, encode(timesBase(secret)), u64(tokens ^ mask(shared)));
    return { tokens, blinding, note, commitment: encode(hide(tokens, blinding)) };
};
const mask = (shared) => toNumber(sha512(cat(words('loomi coin amount'), shared)).slice(0, 8).reverse());
const keyBase = (key) => hashPoint('loomi key image base', key);

// Is this coin for the owner of these keys? Then what is in it, and how to spend it.
const openCoin = (keys, bytes) => {
    const [key, hint, masked, commitment] = [[0, 32], [32, 64], [64, 72], [72, 104]].map(([a, b]) => bytes.slice(a, b));
    const [point, from] = [decode(key), decode(hint)];
    if (!point) return {};
    const member = { key, commitment };
    if (!from) return { member };
    const shared = encode(sumOf([keys.view, from]));
    const offset = hashScalar('loomi one-time address', shared);
    if (!equal(add(timesBase(offset), keys.address.spend), point)) return { member };
    const [tokens, blinding] = [toNumber(masked) ^ mask(shared), hashScalar('loomi coin blinding', shared)];
    if (!same(encode(hide(tokens, blinding)), commitment)) return { member };
    const secret = scalar(offset + keys.spend);
    return { member, coin: { tokens, blinding, secret, member, image: encode(sumOf([secret, keyBase(key)])) } };
};

// The coins of one owner, and all the others to hide them among.
const RING = 8;
class Purse {
    #keys; #coins = []; #known = new Set(); #held = new Set(); #crowd = [];
    constructor(keys) { this.#keys = keys; }

    // What one payment in the ledger made, and the marks it left. In the order of the ledger.
    read(coins, marks) {
        const gone = new Set(marks.map(hex));
        this.#coins = this.#coins.filter((coin) => !gone.has(hex(coin.image)));
        for (const bytes of coins) {
            const { member, coin } = openCoin(this.#keys, bytes);
            if (member) this.#crowd.push(member);
            // Two coins with one mark can only be spent once, so the second is worth nothing.
            if (coin && !this.#known.has(hex(coin.image))) {
                this.#known.add(hex(coin.image));
                if (coin.tokens > 0n) this.#coins.push(coin);
            }
        }
    }

    // Is a coin with this hidden amount in the ledger, whoever it belongs to?
    hasSeen(commitment) { return this.#crowd.some((member) => same(member.commitment, commitment)); }

    total() { return this.#coins.reduce((sum, coin) => sum + coin.tokens, 0n); }

    // Coins for this much and the fee, oldest first. The fee grows with the size of the payment.
    pick(tokens, price, made) {
        for (let steps = 1n; ;) {
            const [picked, need] = [[], tokens + price * steps];
            let sum = 0n;
            for (const coin of this.#coins) {
                if (sum < need && !this.#held.has(hex(coin.image))) {
                    picked.push(coin);
                    sum += coin.tokens;
                }
            }
            if (sum < need) throw new Error("there isn't enough hidden money for this and the fee");
            const real = BigInt(Math.ceil(Math.max(picked.length, made) / 2));
            if (real <= steps) return { picked, fee: price * steps, change: sum - need };
            steps = real;
        }
    }

    hold(coins) { coins.forEach((coin) => this.#held.add(hex(coin.image))); }

    // The coin and seven others. New ones are likelier, because people often spend what they just
    // got. This has to be drawn just like in crowd.rs, or it would show which wallet somebody uses.
    ringOf(coin) {
        const [length, real] = [this.#crowd.length, this.#crowd.indexOf(coin.member)];
        if (length < RING) throw new Error('there are fewer than ' + RING + ' hidden coins, so yours could not hide');
        const places = new Set([real]);
        while (places.size < RING) {
            const first = 2 ** randomBelow(32 - Math.clz32(length)) - 1;
            const age = first + randomBelow(first + 1);
            if (age < length) places.add(length - 1 - age);
        }
        // Sorted, so that the place says nothing.
        const order = (a, b) => hex(a.commitment) < hex(b.commitment) ? -1 : 1;
        return [...places].map((place) => this.#crowd[place]).sort(order);
    }
}

// Proof that what goes in is what comes out: the rest is only blinding, and the prover knows it.
const balanceProof = (inputs, outputs, secret, message) => {
    const nonce = randomScalar();
    const start = encode(timesHiding(nonce));
    const challenge = hashScalar('loomi balance proof', list(inputs), list(outputs), start, message);
    return cat(start, toBytes(scalar(nonce + challenge * secret), 32));
};

// Proof that a hidden amount is not negative. See range_proof.rs for how it works.
const BITS = Array.from({ length: 64 }, (_, i) => i);
const inner = (a, b) => scalar(a.reduce((sum, number, i) => sum + number * b[i], 0n));
const powers = (number) => BITS.reduce((all, i) => (all.push(i ? all[i - 1] * number % ORDER : 1n), all), []);
let bitBases = null;
const rangeProof = (tokens, blinding, commitment) => {
    bitBases = bitBases || ['left', 'right'].map((side) => BITS.map((i) => hashPoint('loomi range proof ' + side + ' base', [i])));
    const [lefts, rights] = bitBases;
    let state = new Uint8Array(64);
    const say = (bytes) => { state = sha512(cat(state, bytes)); };
    const challenge = (...parts) => {
        [...parts, words('challenge')].forEach(say);
        return toNumber(state) % ORDER;
    };
    [words('loomi bulletproof, 64 bits'), commitment].forEach(say);

    // Hide the bits, and a random list for each side that will cover them.
    const ones = BITS.map((i) => tokens >> BigInt(i) & 1n);
    const less = ones.map((bit) => bit - 1n);
    const covers = [BITS.map(randomScalar), BITS.map(randomScalar)];
    const [bitsBlinding, coversBlinding, middleBlinding, lastBlinding] = [0, 0, 0, 0].map(randomScalar);
    const lists = (cover, a, b) => encode(add(timesHiding(cover),
        sumOf(...a.map((number, i) => [number, lefts[i]]), ...b.map((number, i) => [number, rights[i]]))));
    const [bits, blinds] = [lists(bitsBlinding, ones, less), lists(coversBlinding, ...covers)];
    const [y, z] = [challenge(bits, blinds), challenge()];

    const [ys, zz] = [powers(y), z * z % ORDER];
    const l0 = ones.map((bit) => bit - z);
    const r0 = BITS.map((i) => scalar(ys[i] * (less[i] + z) + zz * (1n << BigInt(i))));
    const r1 = BITS.map((i) => ys[i] * covers[1][i] % ORDER);
    const middle = encode(hide(inner(l0, r1) + inner(covers[0], r0), middleBlinding));
    const last = encode(hide(inner(covers[0], r1), lastBlinding));
    const x = challenge(middle, last);
    let l = BITS.map((i) => scalar(l0[i] + covers[0][i] * x));
    let r = BITS.map((i) => scalar(r0[i] + r1[i] * x));
    const numbers = [inner(l, r), zz * blinding + x * middleBlinding + x * x * lastBlinding, bitsBlinding + x * coversBlinding]
        .map((number) => toBytes(scalar(number), 32));
    const w = challenge(...numbers);

    // Fold both lists in half, six times. Only how often each base counts is kept.
    const [leftShares, rightShares, folds] = [BITS.map(() => 1n), powers(invert(y)), []];
    while (l.length > 1) {
        const [size, half] = [l.length, l.length / 2];
        const cross = (lowerLeft) => {
            const terms = BITS.map((i) => {
                const [place, isLower] = [i % half, i % size < half];
                return isLower === lowerLeft
                    ? [r[lowerLeft ? place + half : place] * rightShares[i], rights[i]]
                    : [l[lowerLeft ? place : place + half] * leftShares[i], lefts[i]];
            });
            const product = lowerLeft ? inner(l.slice(0, half), r.slice(half)) : inner(l.slice(half), r.slice(0, half));
            return encode(add(sumOf(...terms), timesBase(product * w)));
        };
        const pair = [cross(true), cross(false)];
        const u = challenge(...pair);
        const back = invert(u);
        folds.push(cat(...pair));
        for (const i of BITS) {
            const isLower = i % size < half;
            leftShares[i] = leftShares[i] * (isLower ? back : u) % ORDER;
            rightShares[i] = rightShares[i] * (isLower ? u : back) % ORDER;
        }
        const fold = (all, a, b) => all.slice(0, half).map((number, i) => (number * a + all[i + half] * b) % ORDER);
        [l, r] = [fold(l, u, back), fold(r, back, u)];
    }
    return cat(bits, blinds, middle, last, ...numbers, toBytes(l[0], 32), toBytes(r[0], 32), list(folds));
};

// Proof that one coin of the ring is being spent, without saying which. See coin_ring.rs.
const ringProof = (coin, ring, standIn, message) => {
    const image = decode(coin.image);
    const taken = minus(decode(standIn.commitment));
    const said = [words('loomi coin ring'), list(ring.map(({ key, commitment }) => cat(key, commitment))), standIn.commitment, coin.image, message];
    // Everything before the last three points is the same each time.
    const next = (...points) => toNumber(sha512(cat(...said, ...points.map(encode)))) % ORDER;
    const points = ring.map(({ key, commitment }) => [decode(key), keyBase(key), add(decode(commitment), taken)]);
    const signer = ring.indexOf(coin.member);
    // Two nonces, never used again. One used twice would give the secrets away.
    const nonces = [randomScalar(), randomScalar()];
    const responses = ring.map(() => [randomScalar(), randomScalar()]);
    let challenge = next(timesBase(nonces[0]), sumOf([nonces[0], points[signer][1]]), timesHiding(nonces[1]));
    const challenges = [];
    for (let step = 1; step <= ring.length; step++) {
        const i = (signer + step) % ring.length;
        challenges[i] = challenge;
        if (i === signer) break;
        const [[one, two], [key, base, difference]] = [responses[i], points[i]];
        challenge = next(add(timesBase(one), sumOf([challenge, key])), sumOf([one, base], [challenge, image]),
            add(timesHiding(two), sumOf([challenge, difference])));
    }
    responses[signer] = [nonces[0] - challenge * coin.secret, nonces[1] - challenge * (coin.blinding - standIn.blinding)];
    return cat(coin.image, toBytes(challenges[0], 32), list(responses.map((two) => cat(...two.map((one) => toBytes(scalar(one), 32))))));
};

const sum = (coins) => coins.reduce((total, coin) => total + coin.blinding, 0n);
const commitments = (coins) => coins.map((coin) => coin.commitment);

// A private payment: some coins go in, new ones come out. Who paid stays hidden among eight.
const ringPayment = (purse, { picked, fee }, created, payout, stamp) => {
    const rings = picked.map((coin) => purse.ringOf(coin));
    // The amounts are shown to balance with new points for the same amounts, so that nobody
    // learns which coins of the rings they belong to.
    const standIns = picked.map(({ tokens }) => {
        const blinding = randomScalar();
        return { blinding, commitment: encode(hide(tokens, blinding)) };
    });
    const paidOut = maybe(payout && cat(sized(payout.to), u64(payout.tokens)));
    const notes = list(created.map((coin) => coin.note));
    const about = sized(cat(text('loomi payment with rings'), paidOut, u64(fee), sized(stamp)));
    const open = (payout ? payout.tokens : 0n) + fee;
    const [inputs, outputs] = [commitments(standIns), commitments(created)];
    const all = open ? [...outputs, encode(timesBase(open))] : outputs;
    const balance = balanceProof(inputs, all, sum(standIns) - sum(created), cat(text('loomi addressed payment'), notes, about));
    const ranges = created.map((coin) => cat(coin.commitment, rangeProof(coin.tokens, coin.blinding, coin.commitment)));
    const payment = cat(list(inputs), list(ranges), balance);

    const members = list(rings.map((ring) => list(commitments(ring))));
    const signed = cat(text('loomi ring payment'), sized(cat(text('loomi spend'), payment, notes, sized(stamp))), members, paidOut, u64(fee));
    const proofs = picked.map((coin, i) => ringProof(coin, rings[i], standIns[i], signed));
    // The ring proofs stand in for signatures and marks of single coins, so there are none of those.
    const none = list(picked.map(() => maybe(null)));
    purse.hold(picked);
    return cat(u32(7), payment, notes, none, none, members, list(proofs), paidOut, u64(fee), sized(stamp));
};

// Everything one person needs, out of one secret of 32 bytes.
const openWallet = (secret) => {
    if (secret.length !== 32) throw new Error('a secret has 32 bytes');
    const key = openKey(secret);
    const hiddenSecret = key.sign(words('loomi hidden keys, never sign this for anyone'));
    const [view, spend] = ['view', 'spend'].map((kind) => hashScalar('loomi ' + kind + ' key', hiddenSecret));
    const address = { view: timesBase(view), spend: timesBase(spend) };
    // Another key for each coin that is traded, so nobody can connect them with each other.
    const marketSecret = key.sign(words('loomi market keys, never sign this for anyone'));
    // Making one takes a moment, and a page that looks at every coin asks for the same ones again and again.
    const marketKeys = new Map();
    const marketKey = (coin) => {
        const id = hex(coin);
        if (!marketKeys.has(id)) marketKeys.set(id, openKey(sha256(cat(text('loomi market key'), sized(marketSecret), sized(coin)))));
        return marketKeys.get(id);
    };

    return {
        key,
        marketKey,
        address,
        openAddress: openAddress(key.pub),
        hiddenAddress: spell('hidden-', cat(encode(address.view), encode(address.spend))),
        newPurse: () => new Purse({ view, spend, address }),
        pay: (to, tokens, stamp) => pay(key, to, tokens, stamp),

        // Nobody sees how much, from whom or to whom.
        payHidden(purse, to, tokens, price, stamp) {
            const coins = purse.pick(amount(tokens), price, 2);
            const created = [newCoin(to, tokens), newCoin(address, coins.change)];
            // Change is always there, even if it is nothing, and either can be the first.
            if (randomBytes(1)[0] & 1) created.reverse();
            return ringPayment(purse, coins, created, null, stamp);
        },

        // Hidden money goes to an open account. Everyone sees how much, but not whose it was.
        unhide(purse, to, tokens, price, stamp) {
            const coins = purse.pick(amount(tokens), price, 1);
            return ringPayment(purse, coins, [newCoin(address, coins.change)], { to, tokens }, stamp);
        },

        // Money of an open account becomes a hidden coin of this wallet. Everyone sees how much.
        hide(from, tokens, stamp) {
            const coin = newCoin(address, openAmount(tokens));
            const about = cat(text('loomi hidden deposit proof'), sized(from.pub), sized(stamp));
            const proof = balanceProof([encode(timesBase(tokens))], [coin.commitment], -coin.blinding, about);
            const rest = cat(sized(from.pub), u64(tokens), coin.commitment, maybe(coin.note), proof, sized(stamp));
            return cat(u32(4), rest, sized(from.sign(cat(text('loomi hidden deposit'), rest))));
        },
    };
};

globalThis.loom = {
    sha256, sha512, cat, hex, unhex, decode, encode, stamp, openAddress, readOpen, readHidden, openWallet, sendCoin, buy, sell,
    newWords, spellWords, seedOf, readWords, openLedger: (...said) => Ledger.open(...said),
    makeWish: (...said) => new Wish(...said), getTestMoney: (...said) => getTestMoney(...said),
    // What somebody would get who sold that many right now.
    worth: (pool, tokens) => settleOne(pool, 'sell', tokens).gets,
    preview: (...said) => preview(...said), openPocket: (...said) => new Pocket(...said),
};
"###;
