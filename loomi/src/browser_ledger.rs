//! The browser_ledger crate is how a wallet in a web page reads the ledger, and catches a machine that lies about it.
//!
//! A page can only ask one machine, the one with a door. So it believes nothing it hears there. All it has to know before is the
//! name of the network. That is a hash of the opening, and the opening says which machines vote and how much they have at stake.
//! After that everything has to fit under a hash that more than two thirds of the stake signed, see agreement and receipt. If
//! one byte is changed, left out or moved, nothing is taken from that answer.
//!
//! It asks for the whole ledger, as everybody does, and looks for its own coins on the computer of whoever opened the page. The
//! machine can't tell which ones those are. For money in the open it asks for a whole group of accounts and picks out the
//! right one. If there are at most a thousand in the network, that is all of them. If there are more, the machine
//! hears one or two digits of the key, so it knows that somebody is one of a sixteenth, or of about 1 in 256.
//!
//! What it can't notice: a machine that shows a ledger from a while ago, where all is true but the newest part is missing. So it
//! says how far behind the clock that is, and never goes back itself.
//!
//! Others can vote later than at the start. How it follows them is in browser_voters.

pub const SCRIPT: &str = r###"
// Did whoever has this key sign this? The points are compared as bytes, and there is one way to write the number.
const signedBy = (pub, message, sig) => {
    const [start, number] = [sig.slice(0, 32), toNumber(sig.slice(32))];
    const place = toNumber(pub);
    const y = BigInt.asUintN(255, place);
    const [good, root] = rootOf(field(y * y - 1n), field(D * y % P * y + 1n));
    if (!good || y >= P || sig.length !== 64 || pub.length !== 32 || number >= ORDER) return false;
    // This takes the challenge times the key away, so x has the sign turned.
    const x = place >> 255n ? root : -root;
    const challenge = toNumber(sha512(cat(start, pub, message))) % ORDER;
    return same(encodeOpen(add(timesBase(number), sumOf([challenge, [x, y, 1n, x * y % P]]))), start);
};

// Reads what a machine wrote down, one thing after the other.
class Reader {
    #bytes; #at = 0;
    constructor(bytes) { this.#bytes = bytes; }
    get at() { return this.#at; }
    since(start) { return this.#bytes.slice(start, this.#at); }
    take(length) {
        if (this.#at + length > this.#bytes.length) throw new Error('something is missing here');
        this.#at += length;
        return this.#bytes.slice(this.#at - length, this.#at);
    }
    u32() { return Number(toNumber(this.take(4))); }
    u64() { return toNumber(this.take(8)); }
    size() { return Number(this.u64()); }
    sized(length) {
        if (this.size() !== length) throw new Error('this has another length than it should');
        return this.take(length);
    }
    list(read) {
        const items = [];
        for (let left = this.size(); left > 0; left--) items.push(read(this));
        return items;
    }
    maybe(read) {
        const [is] = this.take(1);
        if (is > 1) throw new Error('this is neither there nor missing');
        return is ? read(this) : null;
    }
    end() { if (this.#at !== this.#bytes.length) throw new Error('something is left over here'); }
}
const key32 = (reader) => reader.sized(32);

const PERIOD = 600;
// The kinds of things that can be in an opening, by their number.
const readOpeningEvent = (reader, found) => {
    const [start, kind] = [reader.at, reader.u32()];
    if (kind === 0) {
        key32(reader);
        if (reader.u32() !== 0) throw new Error('this opening has something in it that this wallet does not know');
        reader.u64();
        [key32, (r) => r.u64(), key32, (r) => r.sized(64)].forEach((read) => read(reader));
    } else if (kind === 8) found.price = reader.u64();
    else if (kind === 9) found.period = reader.size();
    else if (kind === 10) {
        reader.list((r) => [key32(r), r.u64()]);
        found.reward = reader.u64();
        found.isOpen = true;
    } else if (kind === 14) found.rules = reader.u32();
    else throw new Error('this opening has something in it that this wallet does not know');
    found.events.push(reader.since(start));
};
const readOpening = (bytes) => {
    const [reader, found] = [new Reader(bytes), { events: [], period: PERIOD, rules: 1, price: 0n, reward: 0n, isOpen: false }];
    const seed = key32(reader);
    reader.list(() => {
        reader.u64();
        key32(reader);
        reader.list(() => readOpeningEvent(reader, found));
    });
    const stakes = reader.list((r) => [key32(r), r.u64()]);
    reader.u64();
    reader.take(1);
    [found.startedAt, found.turnMs] = [reader.size(), reader.size()];
    // The addresses of the machines come last. A page can't use those.
    stakes.sort(([a], [b]) => hex(a) < hex(b) ? -1 : 1);
    found.voters = new Map(stakes.map(([key, stake]) => [hex(key), stake]));
    const all = list(stakes.map(([key, stake]) => cat(sized(key), u64(stake))));
    found.stampName = sha256(cat(text('loomi stamp'), sized(seed), all)).slice(0, 16);
    return found;
};

// What a thing in the ledger says about hidden coins: the new ones, and the marks of those that are gone.
const hiddenIn = (bytes) => {
    const reader = new Reader(bytes);
    const kind = reader.u32();
    if (kind === 4) {
        reader.take(40 + 8);
        const commitment = reader.take(32);
        const note = reader.maybe((r) => r.take(72));
        return { coins: note ? [cat(note, commitment)] : [], marks: [] };
    }
    // These name the coins that they use. The rules of today don't allow that any more.
    if ([3, 5, 6].includes(kind)) throw new Error('this ledger has private payments of an old kind, and this wallet can not read those');
    if (kind !== 7) return { coins: [], marks: [] };
    reader.list((r) => r.take(32));
    const amounts = reader.list((r) => {
        const commitment = r.take(32);
        r.take(9 * 32);
        r.list(() => r.take(64));
        return commitment;
    });
    reader.take(64);
    const notes = reader.list((r) => r.take(72));
    const none = (r) => r.maybe(() => { throw new Error('this payment says too much'); });
    reader.list(none);
    reader.list(none);
    reader.list((r) => r.list(() => r.take(32)));
    const marks = reader.list((r) => {
        const image = r.take(32);
        r.take(32);
        r.list(() => r.take(64));
        return image;
    });
    return { coins: notes.map((note, i) => cat(note, amounts[i])), marks };
};

// One hash for everything that was written down, which can grow. See receipt.rs.
const pairHash = (left, right) => sha256(cat([1], left, right));
class Root {
    constructor(count = 0, tops = []) { [this.count, this.tops] = [count, tops]; }
    copy() { return new Root(this.count, this.tops.slice()); }
    add(event) {
        let top = sha256(cat([0], event));
        for (let trees = this.count; trees % 2; trees = (trees - 1) / 2) top = pairHash(this.tops.pop(), top);
        this.tops.push(top);
        this.count++;
    }
    hash() { return this.tops.reduceRight((right, left) => pairHash(left, right)); }
}

const readAccount = (bytes) => {
    const reader = new Reader(bytes);
    const account = {
        owner: hex(key32(reader)), tokens: reader.u64(), person: reader.maybe(key32), coin: reader.maybe((r) => r.sized(64)),
        next: reader.maybe((r) => hex(key32(r))), leaf: sha256(cat([2], bytes)),
    };
    reader.end();
    return account;
};
// The tree forks where the keys differ, so it follows from who is in it. See balance_tree.rs.
const firstDifference = (a, b) => {
    const place = Array.from(a).findIndex((letter, i) => letter !== b[i]);
    return place < 0 ? null : 4 * place + Math.clz32(parseInt(a[place], 16) ^ parseInt(b[place], 16)) - 28;
};
const bitOf = (key, bit) => parseInt(key[bit >> 2], 16) >> 3 - bit % 4 & 1;
const treeOf = (accounts) => {
    if (accounts.length === 1) return accounts[0].leaf;
    const bit = firstDifference(accounts[0].owner, accounts[accounts.length - 1].owner);
    const middle = bit === null ? 0 : accounts.findIndex(({ owner }) => bitOf(owner, bit));
    if (middle < 1) throw new Error('these are not in order');
    return pairHash(treeOf(accounts.slice(0, middle)), treeOf(accounts.slice(middle)));
};
const climb = (start, path) => path.reduce((hash, step) => {
    const reader = new Reader(unhex(step));
    const [side, other] = [reader.u32(), key32(reader)];
    reader.end();
    return side ? pairHash(hash, other) : pairHash(other, hash);
}, start);

const caught = (what) => Object.assign(new Error('this machine showed ' + what + '. nothing from it was used'), { isLie: true });
// Whatever makes no sense in an answer is as bad as a lie.
const believe = (what, check) => {
    try { return check(); } catch (err) { throw err.isLie ? err : caught(what); }
};

class Ledger {
    #ask; #opening; #root; #voters; #purses = []; #digits = { accounts: 0, holdings: 0 }; #votes = new Map();
    turns = 0;

    // The name has to come from somewhere else than the machine. ask gets a path of the door and gives back what it answers.
    static async open(name, ask) {
        const ledger = new Ledger();
        ledger.#ask = async (path) => {
            const answer = await ask(path);
            if (answer.problem) throw new Error(answer.problem);
            return answer;
        };
        const expected = unspell('network-', name, 16);
        const answer = await ledger.#ask('/network');
        ledger.#opening = believe('the opening of another network', () => {
            const bytes = unhex(answer.opening);
            if (!same(sha256(cat(text('loomi network'), sized(bytes))).slice(0, 16), expected)) throw new Error();
            return readOpening(bytes);
        });
        ledger.#root = new Root();
        ledger.#opening.events.forEach((event) => ledger.#root.add(event));
        ledger.#voters = new Voters(ledger.#opening, hex(ledger.#root.hash()));
        ledger.#needRules(ledger.#opening.rules);
        return ledger;
    }

    turnNow() { return Math.floor((Date.now() - this.#opening.startedAt) / this.#opening.turnMs); }
    // How many turns ago the newest thing was that this has seen. If it is many, the machine is behind, or it hides something.
    behind() { return Math.max(0, this.turnNow() - this.turns); }
    // Every payment needs one of these, and what it costs goes by it. Nobody gets one while there are rules that this doesn't know.
    stamp(turn = Math.max(0, this.turnNow())) {
        this.#needRules(this.#voters.rulesIn(Math.floor(turn / this.#opening.period)));
        return stamp(this.#opening.stampName, turn, this.#opening.period);
    }
    // What one step costs with a stamp from this turn, in threads. A small payment is one step.
    price(turn = Math.max(0, this.turnNow())) { return this.#voters.priceIn(Math.floor(turn / this.#opening.period)); }
    // The machines that vote in this turn, and how much each has at stake.
    voters() { return new Map(this.#voters.in(this.#voters.now())); }
    // The rules that count, and if there are new ones to come, from which turn on.
    rules() {
        const [now, [from, version]] = [this.#voters.now(), this.#voters.starts[this.#voters.starts.length - 1]];
        return { version: this.#voters.rulesIn(now), next: from > now ? { turn: from * this.#opening.period, version } : null };
    }
    #needRules(version) {
        if (version > KNOWN_RULES) throw new Error('this network has new rules, and this wallet does not know them yet. it signs nothing now. ' +
            'your money still belongs to you. get the new version of this page');
    }

    // This purse reads along. It has to be there before the first turn is read.
    follow(purse) {
        if (this.turns) throw new Error('this purse would miss what was before');
        this.#purses.push(purse);
        return purse;
    }

    // Read everything new. All of it is checked before any of it is used.
    async catchUp() {
        const [root, voters, events] = [this.#root.copy(), this.#voters.copy(), []];
        for (let next = this.turns; ;) {
            const page = await this.#ask('/turns/' + next);
            const vote = believe('turns that nobody can read', () => {
                const written = page.events.map(unhex);
                for (const [turn, count] of page.turns) {
                    const those = written.splice(0, count);
                    if (!(turn >= next && turn < page.ask_next_from_turn) || !(count > 0) || those.length !== count) throw new Error();
                    those.forEach((event) => root.add(event));
                    voters.read(turn, those, hex(root.hash()));
                    events.push(...those);
                }
                if (written.length) throw new Error();
                voters.rest(page.ask_next_from_turn);
                return page.votes && this.#decided(page.votes, voters);
            });
            if (vote) {
                if (vote.root !== hex(root.hash()) || vote.turns !== voters.turns) throw caught('something else than what the machines agreed on');
                [this.turns, this.#root, this.#voters] = [vote.turns, root, voters];
                break;
            }
            if (!(page.ask_next_from_turn > next)) throw caught('turns that lead nowhere');
            next = page.ask_next_from_turn;
        }
        const found = events.map(hiddenIn).filter(({ coins, marks }) => coins.length || marks.length);
        found.forEach(({ coins, marks }) => this.#purses.forEach((purse) => purse.read(coins, marks)));
    }

    // How many threads this key has in the open, and how much it has of a coin.
    money(pub) { return this.#amount('accounts', 'balances', hex(pub)); }
    coin(coin, pub) {
        return this.#amount('holdings', 'holdings', hex(sha256(cat(text('loomi holding'), u32(0), sized(coin), sized(pub)))));
    }

    async #amount(kind, tree, key) {
        // It starts by saying nothing about the key at all, and never says more than two digits of it.
        let answer = await this.#ask('/' + kind + '/' + key.slice(0, this.#digits[kind]));
        while (answer.too_many && this.#digits[kind] < 2) {
            this.#digits[kind]++;
            answer = await this.#ask('/' + kind + '/' + key.slice(0, this.#digits[kind]));
        }
        // Who votes that far ahead is in turns that it hasn't read.
        if (!this.#voters.for(answer.up_to_turn + 1)) await this.catchUp();
        return believe('an amount without proof', () => {
            const vote = this.#decided(answer.votes, this.#voters);
            for (const group of answer.groups) {
                const accounts = group.accounts.map((account) => readAccount(unhex(account)));
                // Each one names the next, so a gap shows that somebody has nothing.
                const mine = accounts.find(({ owner, next }) => owner === key || owner < key && (next === null || key < next));
                if (!mine) continue;
                if (hex(climb(treeOf(accounts), group.path)) !== vote[tree] || mine.person || mine.coin) throw new Error();
                return mine.owner === key ? mine.tokens : 0n;
            }
            throw caught('everybody but the one it was asked for');
        });
    }

    // What more than two thirds of the stake pledged. See certain in agreement.rs.
    #decided(votes) {
        const said = votes.join();
        if (!this.#votes.has(said)) {
            const [counts, voters] = [new Map(), this.#opening.voters];
            const total = [...voters.values()].reduce((sum, stake) => sum + stake, 0n);
            if (votes.length > 2 * voters.size) throw caught('more votes than there are machines');
            for (const bytes of new Set(votes)) {
                const reader = new Reader(unhex(bytes));
                const voter = key32(reader);
                const start = reader.at;
                const slot = reader.size();
                key32(reader);
                const [root, balances, holdings] = [0, 0, 0].map(() => reader.maybe((r) => hex(key32(r))));
                const choice = reader.since(start);
                const [sig, stake] = [reader.sized(64), voters.get(hex(voter)) || 0n];
                reader.end();
                // Somebody with more than two thirds alone doesn't have to wait for anybody before a pledge.
                const labels = 3n * stake > 2n * total ? ['loomi pledge', 'loomi vote'] : ['loomi pledge'];
                if (!stake || !labels.some((label) => signedBy(voter, cat(text(label), choice), sig))) continue;
                const count = counts.get(hex(choice)) || { voters: new Map(), turns: slot, root, balances, holdings };
                counts.set(hex(choice), count);
                count.voters.set(hex(voter), stake);
            }
            const enough = [...counts.values()].filter((count) => 3n * [...count.voters.values()].reduce((a, b) => a + b) > 2n * total);
            if (enough.length !== 1) {
                throw caught('too few votes. or others vote in this network now than at its start, and this wallet does not know them yet');
            }
            // The last few are enough. Everybody asks for the same ones.
            if (this.#votes.size > 4) this.#votes.clear();
            this.#votes.set(said, enough[0]);
        }
        const vote = this.#votes.get(said);
        if (vote.turns < this.turns) throw caught('something older than what this wallet has seen');
        return vote;
    }
}
"###;
