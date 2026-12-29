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
    get left() { return this.#bytes.length - this.#at; }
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
    // A page can't use the addresses of the machines. They have four or sixteen bytes and a port. How big a gift is comes last.
    reader.list((r) => [key32(r), r.take(r.u32() ? 16 : 4), r.take(2)]);
    found.gift = reader.left ? reader.u64() : 0n;
    reader.end();
    stakes.sort(([a], [b]) => hex(a) < hex(b) ? -1 : 1);
    found.voters = new Map(stakes.map(([key, stake]) => [hex(key), stake]));
    const all = list(stakes.map(([key, stake]) => cat(sized(key), u64(stake))));
    found.stampName = sha256(cat(text('loomi stamp'), sized(seed), all)).slice(0, 16);
    return found;
};

// Did somebody make a coin with this? There are three ways, see user_coin.rs, and readNewCoin for what is in it.
const isNewCoin = (event) => {
    const [kind, plan, action] = [0, 44, 48].map((at) => Number(toNumber(event.slice(at, at + 4))));
    return kind === 0 && plan === 3 && [0, 5, 6].includes(action);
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
    #ask; #opening; #root; #voters; #purses = []; #coins = []; #digits = { accounts: 0, holdings: 0 }; #votes = new Map();
    #reading = null; #watched = new Map();
    turns = 0;

    // The name has to come from somewhere else than the machine. ask gets a path of the door and gives back what it answers. If it
    // gets something as text too, that is to be sent there.
    static async open(name, ask) {
        const ledger = new Ledger();
        ledger.#ask = async (...said) => {
            const answer = await ask(...said);
            if (answer.problem) throw Object.assign(new Error(answer.problem), { isRefusal: true });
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

    // How much test money somebody gets here. The opening says so, and it is nothing where nobody gives any.
    get gift() { return this.#opening.gift; }
    // Hand in a payment or a wish. That it was taken only means that it is on its way.
    send(path, bytes) { return this.#ask(path, hex(bytes)); }
    // Can nothing with this stamp be written down any more? It goes by what is settled.
    isOver(stamp) { return this.turns > (Number(toNumber(stamp.slice(0, 4).reverse())) + 2) * this.#opening.period - 1; }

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

    // Read everything new. All of it is checked before any of it is used. Whoever asks while it still reads waits for the same, or
    // everything would be counted twice.
    catchUp() {
        this.#reading = this.#reading || this.#readOn().finally(() => { this.#reading = null; });
        return this.#reading;
    }
    async #readOn() {
        const [root, voters, events, made] = [this.#root.copy(), this.#voters.copy(), [], []];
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
                    made.push(...those.filter(isNewCoin).map((event) => ({ ...readNewCoin(event), turn })));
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
        made.forEach((coin) => this.#coins.push({ ...coin, number: this.#coins.length + 1, counted: this.#countedFor(coin.turn) }));
        if (this.#watched.size) events.map(hex).filter((id) => this.#watched.has(id)).forEach((id) => this.#watched.set(id, true));
        const found = events.map(hiddenIn).filter(({ coins, marks }) => coins.length || marks.length);
        found.forEach(({ coins, marks }) => this.#purses.forEach((purse) => purse.read(coins, marks)));
    }

    // How many threads a market that opened in this turn counts as if they were there. See open in market.rs.
    #countedFor(turn) {
        if (this.#opening.rules >= 7) return 5000n * 1000000n;
        return this.#voters.rulesIn(Math.floor(turn / this.#opening.period)) >= 6 ? 5000n : 1000n;
    }

    // Hand in something signed, and wait until it is settled. last is the last turn it is good for, if that is before its stamp runs out.
    async settle(bytes, stamp, last = Infinity) {
        const id = hex(bytes);
        this.#watched.set(id, false);
        try {
            // If the line breaks right now, it may have arrived. So only a no counts as a no.
            await this.send('/transaction', bytes).catch((err) => { if (err.isRefusal) throw err; });
            for (let [round, silent] = [1, 0]; ; round++) {
                await wait(1000);
                const isHeard = await this.catchUp().then(() => true, (err) => { if (err.isLie) throw err; });
                if (this.#watched.get(id)) return;
                if (isHeard && (this.isOver(stamp) || this.turns > last)) throw new Error('nobody wrote this down, and now it is too late for it. nothing happened');
                silent = isHeard ? 0 : silent + 1;
                if (silent === 60) throw new Error('this machine does not answer any more, so nobody knows yet if this was written down. open this page again later, and it finds out');
                // A machine that was started again has forgotten it. If it says no, it may just have it already.
                if (round % 20 === 0) await this.send('/transaction', bytes).catch(() => {});
            }
        } finally { this.#watched.delete(id); }
    }

    // Every coin that somebody made, the oldest first. The label has the number in it, which nobody can choose. like has the labels of
    // those that somebody could mix it up with.
    coins() {
        const label = ({ ticker, number }) => ticker ? ticker + '-' + number : String(number);
        return this.#coins.map((coin) => ({ ...coin, label: label(coin), like: this.#coins.filter((other) => isLike(coin, other)).map(label) }));
    }

    // What is in the market of a coin, with proof. The price is threads for coins, and what is inside are the threads that are really there.
    async market(id, seen = new Map()) {
        const made = this.#coins.find((coin) => same(coin.id, id));
        if (!made || !made.hasMarket) throw new Error('this coin has no market');
        const part = (number) => this.#amount('holdings', 'holdings', hex(sha256(cat(text('loomi holding'), u32(5), sized(id), u32(number)))), seen);
        const [inside, coins, traded] = [await part(0), await part(1), await part(6)];
        return { inside, threads: inside + made.counted, coins, traded };
    }

    // How many threads this key has in the open, and how much it has of a coin.
    money(pub, seen) { return this.#amount('accounts', 'balances', hex(pub), seen); }
    coin(coin, pub, seen) {
        return this.#amount('holdings', 'holdings', hex(sha256(cat(text('loomi holding'), u32(0), sized(coin), sized(pub)))), seen);
    }

    // All that a wallet has, for somebody who only has the secret. Each coin is traded with a key of its own, so nobody can see
    // that they belong together. The wallet can make each of these keys again, and looks at every coin that was ever made.
    // The purse has to have read along. What isn't found is a coin that is set aside in an offer, or that a program holds.
    async everything(wallet, purse) {
        const [seen, coins] = [new Map(), []];
        for (const { id: coin } of this.#coins) {
            const key = wallet.marketKey(coin);
            const [amount, threads] = [await this.coin(coin, key.pub, seen), await this.money(key.pub, seen)];
            if (amount || threads) coins.push({ coin, key, amount, threads });
            // Somebody may have sent some to the address that everyone can see.
            const open = await this.coin(coin, wallet.key.pub, seen);
            if (open) coins.push({ coin, key: wallet.key, amount: open, threads: 0n });
        }
        return { hidden: purse.total(), open: await this.money(wallet.key.pub, seen), coins };
    }

    async #amount(kind, tree, key, seen = new Map()) {
        // Each one names the next, so a gap shows that somebody has nothing.
        const accounts = await this.#accounts(kind, tree, key, seen);
        const mine = accounts.find(({ owner, next }) => owner === key || owner < key && (next === null || key < next));
        if (!mine) throw caught('everybody but the one it was asked for');
        if (mine.person || mine.coin) throw caught('something that is not an amount');
        return mine.owner === key ? mine.tokens : 0n;
    }

    // The accounts around this key, all of them checked. What is in seen isn't asked for again.
    async #accounts(kind, tree, key, seen) {
        // It starts by saying nothing about the key at all, and never says more than two digits of it.
        const path = () => '/' + kind + '/' + key.slice(0, this.#digits[kind]);
        if (seen.has(path())) return seen.get(path());
        let answer = await this.#ask(path());
        while (answer.too_many && this.#digits[kind] < 2) {
            this.#digits[kind]++;
            if (seen.has(path())) return seen.get(path());
            answer = await this.#ask(path());
        }
        // Who votes that far ahead is in turns that it hasn't read.
        if (!this.#voters.for(answer.up_to_turn + 1)) await this.catchUp();
        const accounts = believe('an amount without proof', () => {
            const vote = this.#decided(answer.votes, this.#voters);
            return answer.groups.flatMap((group) => {
                const accounts = group.accounts.map((account) => readAccount(unhex(account)));
                if (hex(climb(treeOf(accounts), group.path)) !== vote[tree]) throw new Error();
                return accounts;
            });
        });
        seen.set(path(), accounts);
        return accounts;
    }

    // What more than two thirds of the stake pledged. See certain in agreement.rs.
    #decided(votes, known) {
        const said = votes.join();
        if (known !== this.#voters || !this.#votes.has(said)) {
            const all = votes.map((bytes) => {
                const reader = new Reader(unhex(bytes));
                const vote = readVote(reader);
                reader.end();
                return vote;
            });
            // They are all for the same thing, or something is wrong.
            const [first] = all;
            if (!first || all.some((vote) => !same(vote.choice, first.choice))) throw caught('votes that do not fit together');
            const voters = known.for(first.slot);
            if (!voters) throw caught('votes for a time that is too far ahead');
            const [enough, signed] = [2n * total(voters.values()), new Map()];
            for (const vote of all) {
                const stake = voters.get(vote.voter) || 0n;
                // Somebody with more than two thirds alone doesn't have to wait for anybody before a pledge.
                const labels = 3n * stake > enough ? ['loomi pledge', 'loomi vote'] : ['loomi pledge'];
                if (stake && !signed.has(vote.voter) && labels.some((label) => isSigned(vote, label))) signed.set(vote.voter, stake);
            }
            if (3n * total(signed.values()) <= enough) throw caught('too few votes');
            const vote = { turns: first.slot, root: first.root, balances: first.balances, holdings: first.holdings };
            if (known !== this.#voters) return this.#notOlder(vote);
            // The last few are enough. Everybody asks for the same ones.
            if (this.#votes.size > 4) this.#votes.clear();
            this.#votes.set(said, vote);
        }
        return this.#notOlder(this.#votes.get(said));
    }

    #notOlder(vote) {
        if (vote.turns < this.turns) throw caught('something older than what this wallet has seen');
        return vote;
    }
}
"###;
