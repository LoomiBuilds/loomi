//! The browser_voters crate is how a wallet in a web page knows who votes now, what a payment costs, and which rules count.
//!
//! The machine that a page talks to could say anything about that. So the page works it out from the ledger, as every machine
//! does, starting with the opening. The rules are the ones in stake_book, price and versions, and they are written here once
//! more in JavaScript. The tests let both read the same ledger and compare.
//!
//! Who votes changes only after more than two thirds of those who voted before confirmed it, with signatures that are in the
//! ledger. So somebody who writes a ledger of their own can't put themselves in it as a voter. This checks those
//! signatures, and the ones of everybody who puts money in or takes it out. It doesn't check whether they had
//! that money. Honest machines did, or they wouldn't have voted for it.
//!
//! There is one thing the machines sign that this doesn't check, because it would take a page minutes for every day of the
//! ledger: the chain of hashes between the turns. Without it the number of each turn is only what the door says. The order of
//! everything is certain, and so is how much was written at each turn for which a vote is in the ledger, since the vote says so.
//! In between, a lying machine could say that something came a few turns earlier or later than it did. If that is over
//! the end of a period, a stake that is real counts a period too soon or too late here, or a price is a bit wrong, and then the
//! next answer or the next payment is refused. It can't make up a voter with it.
//!
//! What this can't notice is the same as for a visitor: voters from long ago who have nothing to lose any more.

pub const SCRIPT: &str = r###"
// So many periods of all that is written in stake_book, price and versions.
const [LOCKED, AHEAD, NOTICE, NEVER] = [20, 2, 6, Infinity];
// The rules this wallet knows. With newer ones it could sign something that gives away too much.
const KNOWN_RULES = 7;
const TURN_BYTES = 56 * 1024;

const add2 = (map, key, more) => map.set(key, (map.get(key) || 0n) + more);
const total = (numbers) => [...numbers].reduce((sum, number) => sum + number, 0n);

// A vote, and everything that was voted for as one piece.
const readVote = (reader) => {
    const pub = key32(reader);
    const start = reader.at;
    const slot = reader.size();
    key32(reader);
    const [root, balances, holdings] = [0, 0, 0].map(() => reader.maybe((r) => hex(key32(r))));
    const choice = reader.since(start);
    return { pub, voter: hex(pub), slot, root, balances, holdings, choice, sig: reader.sized(64) };
};
const isSigned = (vote, label) => signedBy(vote.pub, cat(text(label), vote.choice), vote.sig);

// Two signatures of one machine that can't both be true. See two_stories.rs.
const readLiar = (reader) => {
    const kind = reader.u32();
    if (kind === 0) {
        const pub = key32(reader);
        const [one, other] = [0, 0].map(() => {
            const start = reader.at;
            const number = reader.u64();
            [0, 0, 0].forEach(() => key32(reader));
            const signed = reader.since(start);
            if (!signedBy(pub, cat(text('loomi turn'), signed), reader.sized(64))) throw new Error('nobody signed this');
            return { number, signed: hex(signed) };
        });
        if (one.number !== other.number || one.signed === other.signed) throw new Error('this is only one story');
        return hex(pub);
    }
    const label = ['loomi vote', 'loomi pledge'][kind - 1];
    const [one, other] = [readVote(reader), readVote(reader)];
    const isTwo = one.voter === other.voter && one.slot === other.slot && hex(one.choice) !== hex(other.choice);
    if (!label || !isTwo || !isSigned(one, label) || !isSigned(other, label)) throw new Error('this proves nothing');
    return one.voter;
};

class Voters {
    // root is the hash of everything in the opening.
    constructor(opening, root) {
        if (!opening) return;
        this.period = opening.period;
        this.reward = opening.reward;
        this.isOpen = opening.isOpen;
        this.parts = [...opening.voters].map(([owner, tokens]) => ({ owner, tokens, put: -1, taken: NEVER, free: NEVER, was: 0n }));
        this.fixed = [[0, new Map(opening.voters)]];
        this.turns = 0;
        this.roots = [[0, root]];
        [this.here, this.away, this.liars] = [new Set(), new Set(), new Set()];
        [this.said, this.starts] = [new Map(), [[0, opening.rules]]];
        [this.least, this.prices, this.bytes] = [opening.price, [opening.price, opening.price], 0];
    }

    // Changes in a copy don't count until all of it was checked.
    copy() { return Object.assign(Object.create(Voters.prototype), structuredClone({ ...this })); }

    now() { return Math.floor(this.turns / this.period); }
    in(period) { return this.fixed.findLast(([from]) => from <= period)[1]; }
    // Who votes for a ledger with so many turns. Nothing if that isn't known yet.
    for(turns) {
        const period = Math.floor((turns - 1) / this.period);
        return !this.isOpen || period < this.now() + AHEAD ? this.in(period) : null;
    }
    rulesIn(period) { return this.starts.findLast(([from]) => from <= period)[1]; }

    // Turns in which nothing was written.
    rest(turns) {
        while (this.turns < turns) {
            const end = (this.now() + 1) * this.period;
            this.turns = Math.min(end, turns);
            if (this.turns === end) this.#endPeriod(this.now() - 1);
        }
    }

    // The next turn in which something was written, and the hash of everything up to then.
    read(turn, events, root) {
        if (turn < this.turns) throw new Error('this turn is over');
        this.rest(turn);
        // How long it is when it is sent, see packed.rs. What payments cost later goes by that.
        const stamps = new Set();
        let size = 8 + 32 + 8 + 8;
        for (const event of events) {
            size += this.#sizeOf(event, stamps);
            if (this.isOpen) this.#look(event);
        }
        this.bytes += Math.min(size, TURN_BYTES);
        this.roots.push([turn + 1, root]);
        this.rest(turn + 1);
    }

    #sizeOf(event, stamps) {
        // An ordinary payment: the first kind of plan in the first kind of event, with the same amount twice.
        const isPayment = [0, 1, 2, 3, 44, 45, 46, 47].every((i) => event[i] === 0) && same(event.slice(48, 56), event.slice(96, 104));
        if (!isPayment) return 4 + event.length;
        const stamp = hex(event.slice(112, 144));
        if (stamps.has(stamp)) return 141;
        if (stamps.size === 256) return 4 + event.length;
        stamps.add(stamp);
        return 141 + 32;
    }

    #look(event) {
        const reader = new Reader(event);
        const kind = reader.u32();
        if (kind === 11) {
            const vote = readVote(reader);
            const known = this.roots.findLast(([slot]) => slot <= vote.slot);
            const isNow = vote.slot > this.now() * this.period && vote.slot <= this.turns;
            // The machine that voted says what was written up to there, so nothing can have been moved past it.
            if (!isNow || !known || known[1] !== vote.root || this.here.has(vote.voter) || this.liars.has(vote.voter)) {
                throw new Error('this vote is for something else');
            }
            if (!this.in(this.now()).has(vote.voter) || !isSigned(vote, 'loomi vote')) throw new Error('nobody can vote like this');
            this.here.add(vote.voter);
        } else if (kind === 12) {
            this.#punish(readLiar(reader));
        } else if (kind === 13) {
            const pub = key32(reader);
            const [voter, version] = [hex(pub), reader.u32()];
            key32(reader);
            const signed = reader.since(4);
            const [old, when] = this.said.get(voter) || [this.starts[0][1], -1];
            const isNew = when !== this.now() && version !== old && version > 0;
            const mayVote = !this.liars.has(voter) && this.in(this.now()).has(voter);
            if (!isNew || !mayVote || !signedBy(pub, cat(text('loomi ready'), signed), reader.sized(64))) throw new Error('nobody can say this');
            this.said.set(voter, [version, this.now()]);
        } else if (kind === 0) {
            const pub = key32(reader);
            if (reader.u32() !== 6) return;
            const isTaking = reader.u32() === 1;
            const taken = isTaking ? reader.u64() : 0n;
            const tokens = reader.u64();
            key32(reader);
            if (!signedBy(pub, reader.since(4), reader.sized(64))) throw new Error('nobody signed this');
            if (isTaking) this.#take(hex(pub), taken);
            else this.#put(hex(pub), tokens);
        }
    }

    #put(owner, tokens) {
        if (this.liars.has(owner) || tokens <= 0n || total(this.parts.map((part) => part.tokens)) + tokens > MOST >> 1n) {
            throw new Error('this can not be put in');
        }
        this.parts.push({ owner, tokens, put: this.now(), taken: NEVER, free: NEVER, was: 0n });
    }

    // The newest goes first.
    #take(owner, tokens) {
        const staying = this.parts.filter((part) => part.taken === NEVER);
        const mine = staying.filter((part) => part.owner === owner).reverse();
        const sum = (parts) => total(parts.map((part) => part.tokens));
        if (tokens <= 0n || tokens > sum(mine) || tokens >= sum(staying)) throw new Error('there is not so much to take out');
        let left = tokens;
        for (const part of mine) {
            const some = left < part.tokens ? left : part.tokens;
            left -= some;
            part.tokens -= some;
            this.parts.push({ ...part, tokens: some, taken: this.now() });
        }
        this.parts = this.parts.filter((part) => part.tokens > 0n);
    }

    #punish(liar) {
        const parts = this.parts.filter((part) => part.owner === liar);
        if (this.liars.has(liar) || !parts.length) throw new Error('this one has nothing to lose');
        for (const part of parts) {
            part.was = part.tokens;
            part.tokens /= 2n;
            part.taken = Math.min(part.taken, this.now());
            if (part.free !== NEVER) part.free = Math.max(part.free, this.now() + LOCKED);
        }
        this.liars.add(liar);
        this.here.delete(liar);
    }

    #endPeriod(period) {
        this.prices.push(this.#priceAfter(this.prices[this.prices.length - 1], this.bytes));
        this.bytes = 0;
        // The last hash is still needed, because nothing may be written for a while.
        this.roots = this.roots.slice(-1);
        if (!this.isOpen) return;
        const voters = this.in(period);
        const all = total(voters.values());
        const absent = [...voters].filter(([voter]) => !this.here.has(voter));
        this.here.forEach((voter) => this.away.delete(voter));
        if (this.#confirm(period, voters)) this.#miss(absent.map(([voter, tokens]) => [voter, this.reward * tokens / all]));
        this.here.clear();
        this.parts = this.parts.filter((part) => part.free > this.now());
    }

    // If enough were there, they confirmed all that was written before this period, and that decides who votes in the next but one.
    #confirm(last, voters) {
        const honest = (stakes) => new Map([...stakes].filter(([voter]) => !this.liars.has(voter)));
        const here = total([...this.here].map((voter) => voters.get(voter)));
        if (here * 3n <= total(honest(voters).values()) * 2n) return false;
        const [from, next] = [last + AHEAD, new Map()];
        for (const part of this.parts.filter((part) => part.put < last)) {
            if (part.taken >= last) add2(next, part.owner, part.tokens > part.was ? part.tokens : part.was);
            else if (part.free === NEVER) part.free = from + LOCKED;
        }
        if (next.size) this.fixed.push([from, next]);
        this.#confirmRules(last, honest(this.in(from)));
        return true;
    }

    // Whoever was away twice in a row loses what they would have earned.
    #miss(absent) {
        const away = this.away;
        this.away = new Set(absent.map(([voter]) => voter));
        for (const [voter, share] of absent.filter(([voter]) => away.has(voter) && !this.liars.has(voter))) {
            let left = share;
            for (const part of this.parts.filter((part) => part.owner === voter)) {
                const lost = left < part.tokens ? left : part.tokens;
                part.tokens -= lost;
                left -= lost;
            }
        }
        this.parts = this.parts.filter((part) => part.tokens > 0n);
    }

    // New rules start a while after three quarters know them.
    #confirmRules(last, voters) {
        this.said = new Map([...this.said].filter(([voter]) => voters.has(voter)));
        if (this.starts[this.starts.length - 1][0] > last) return;
        const version = this.rulesIn(last) + 1;
        const ready = [...voters].filter(([voter]) => {
            const [known, when] = this.said.get(voter) || [0, 0];
            return known >= version && when < last;
        });
        const all = total(voters.values());
        if (all > 0n && total(ready.map(([, tokens]) => tokens)) * 4n >= all * 3n) this.starts.push([last + NOTICE, version]);
    }

    // At most an eighth up or down, by how full the turns of a period were. See price.rs.
    #priceAfter(price, bytes) {
        const half = BigInt(this.period) * BigInt(TURN_BYTES) / 2n;
        const far = BigInt(bytes) - half;
        const change = (price * (far < 0n ? -far : far) + half * 8n - 1n) / (half * 8n);
        const found = far > 0n ? price + change : price - change;
        return found < this.least ? this.least : found;
    }
    // If it is so far ahead that it can still change, this is what it will be if nobody writes anything until then.
    priceIn(period) {
        if (period < this.prices.length) return this.prices[period];
        let price = this.#priceAfter(this.prices[this.prices.length - 1], this.bytes);
        for (let i = this.prices.length; i < period && price !== this.least; i++) price = this.#priceAfter(price, 0);
        return price;
    }
}
"###;
