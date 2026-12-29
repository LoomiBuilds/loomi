//! The browser_market crate lets a wallet in a web page buy, sell and send coins that people made.
//!
//! It believes nobody about a price. What a coin is called comes out of the ledger, and what is in its market comes with the votes
//! of the machines, see browser_ledger. From that it works out by itself what an order would get, with the same sums as
//! pool, squeeze and preview, so a machine that lies about a price is caught before anybody signs. The tests compare all of
//! these numbers with the ones from Rust.
//!
//! A trade is up to three things in the ledger. Money comes out of hiding, to a key that is only for this coin. That key signs the order.
//! Then what is left goes back into hiding. Everybody can read each of them, with the amounts, and that they belong together.
//! What isn't in there is whose key it is.
//!
//! The page can be closed in the middle. Then the money or the coins are with that key, and the words of the wallet
//! bring it back, see everything in browser_ledger. If there were more than a thousand things in the tree of coins, the numbers
//! of one market can come from two turns next to each other. Then a preview is off by what one turn moved.

pub const SCRIPT: &str = r###"
// What stays out of each trade, in thousandths, and what the maker gets of that. See pool.rs and market.rs.
const [POOL_PART, MAKER_PART] = [10n, 5n];
const withoutPart = (threads) => threads * (1000n - POOL_PART) / 1000n;
const larger = (a, b) => a > b ? a : b;
const smaller = (a, b) => a < b ? a : b;

// One order, alone in its turn. If it would get less than it wants, the pool stays as it is.
const settleOne = (pool, side, brings, least = 1n) => {
    const isBuy = side === 'buy';
    // What it brings counts twice in the price, see pool.rs.
    const gets = isBuy ? withoutPart(brings) * pool.coins / (pool.threads + 2n * withoutPart(brings))
        : withoutPart(brings * pool.threads / (pool.coins + 2n * brings));
    if (gets < least) return { gets: 0n, pool };
    return { gets, pool: isBuy ? { threads: pool.threads + brings, coins: pool.coins - gets } : { threads: pool.threads - gets, coins: pool.coins + brings } };
};

// The most threads that a machine could earn by going one turn before this order. See squeeze.rs.
const squeezed = (pool, side, brings, least) => {
    const other = side === 'buy' ? 'sell' : 'buy';
    const gains = (its) => {
        const first = settleOne(pool, side, its);
        const then = settleOne(first.pool, side, brings, least);
        if (!first.gets || !then.gets) return 0n;
        return [1n, 2n, 3n, 4n, 6n, 10n].reduce((best, parts) => {
            let [now, back] = [then.pool, 0n];
            for (let i = 0n; i < parts; i++) {
                const out = settleOne(now, other, first.gets / parts + (i < first.gets % parts ? 1n : 0n));
                [now, back] = [out.pool, back + out.gets];
            }
            const [more, traded] = [back - its, side === 'buy' ? its + back : first.gets * 2n];
            return larger(best, (side === 'buy' ? more : more * pool.threads / pool.coins) + traded * MAKER_PART / 1000n);
        }, 0n);
    };
    // The more it brings, the less the order gets. Find where that is too little.
    let [fine, tooMuch] = [0n, smaller(side === 'buy' ? larger(brings * 4n, pool.threads) : pool.coins, MOST - 1n) + 1n];
    while (tooMuch - fine > 1n) {
        const middle = fine + (tooMuch - fine) / 2n;
        if (settleOne(settleOne(pool, side, middle).pool, side, brings, least).gets) fine = middle;
        else tooMuch = middle;
    }
    // Sixty sizes, and then again close to the best one.
    let [from, to, best] = [0n, fine, { its: 0n, gains: 0n }];
    for (let round = 0; round < 2; round++) {
        const step = larger((to - from) / 60n, 1n);
        for (let its = from; its <= to; its += step) {
            const found = gains(its);
            if (found > best.gains) best = { its, gains: found };
        }
        [from, to] = [larger(best.its - step, 0n), smaller(best.its + step, fine)];
    }
    return best.gains;
};

// What an order would get at the newest price, and what to insist on. Nobody can know who else comes before it has its turn. See
// preview.rs. Without a number of percent it picks the widest limit up to five that leaves a cheating machine nothing.
const preview = (pool, side, brings, percent) => {
    const { gets, pool: after } = settleOne(pool, side, amount(brings));
    if (!gets) throw new Error('that is too little to get anything for it');
    if (percent !== undefined && !(Number.isInteger(percent) && percent >= 0 && percent < 100)) throw new Error('this is not a number of percent');
    const least = (percent) => larger((gets * BigInt(100 - percent) + 99n) / 100n, 1n);
    const earns = (percent) => squeezed(pool, side, brings, least(percent));
    const chosen = percent === undefined ? [5, 4, 3, 2].find((percent) => !earns(percent)) || 1 : percent;
    const isBuy = side === 'buy';
    const [now, then] = isBuy ? [brings * pool.coins, gets * pool.threads] : [brings * pool.threads, gets * pool.coins];
    return {
        side, brings, gets,
        // How much worse that is than the price that stands there, in percent.
        worse: isBuy ? larger(now * 100n / then - 100n, 0n) : 100n - smaller(then * 100n / now, 100n),
        // What a buyer would have after selling all of it again right away.
        back: isBuy ? settleOne(after, 'sell', gets).gets : 0n,
        percent: chosen, least: least(chosen), squeezed: earns(chosen),
    };
};

// What somebody wrote when they made a coin. See user_coin.rs.
const readNewCoin = (event) => {
    const reader = new Reader(event);
    const letters = (r) => new TextDecoder('utf-8', { fatal: true }).decode(r.take(r.size()));
    reader.u32();
    const maker = key32(reader);
    reader.u32();
    const [action, supply] = [reader.u32(), reader.u64()];
    const [name, ticker] = action ? [letters(reader), letters(reader)] : [null, null];
    const hasMarket = action === 6;
    // The picture has 32 rows with 32 dots, two in each byte. The colors are in coin_look.rs.
    const [said, picture] = hasMarket ? [letters(reader), reader.maybe((r) => r.sized(512))] : ['', null];
    return { id: event.slice(-64), maker, supply, name, ticker, hasMarket, text: said, picture };
};
// Words that look alike come out the same, as in coin_finder.rs.
const looks = (said) => said.replace(/ /g, '').toLowerCase().replace(/[0-9i]/g, (sign) => sign === 'i' ? 'l' : 'olzeasgtbg'[sign])
    .replace(/rn/g, 'm').replace(/vv/g, 'w');
const isLike = (one, other) => one !== other && one.name && other.name && (looks(one.ticker) === looks(other.ticker) || looks(one.name) === looks(other.name));

// An order may take so many turns longer than it should. The least that somebody wants still holds then.
const ON_ITS_WAY = 60;

// What people do with a wallet. Each of these waits until it is settled. tell hears which step it is at: out for money that comes out
// of hiding, order, send, and home for what goes back into hiding.
class Pocket {
    #ledger; #wallet; #purse; #tell; #isBusy = false;
    constructor(ledger, wallet, purse, tell = () => {}) { [this.#ledger, this.#wallet, this.#purse, this.#tell] = [ledger, wallet, purse, tell]; }

    // Somebody who clicks twice doesn't want to pay twice.
    async #alone(work) {
        if (this.#isBusy) throw new Error('one thing after the other. this wallet still works on the last one');
        this.#isBusy = true;
        try { return await work(); } finally { this.#isBusy = false; }
    }

    // Returns the fee.
    async #send(step, sign, last) {
        const turn = Math.max(0, this.#ledger.turnNow());
        const [price, stamp] = [this.#ledger.price(turn), this.#ledger.stamp(turn)];
        const bytes = sign(price, stamp);
        this.#tell(step);
        await this.#ledger.settle(bytes, stamp, last);
        return price;
    }

    // This key needs so many threads and the fee. What it doesn't have comes out of hiding. Returns what it has then.
    async #fund(key, threads) {
        for (let tries = 0; tries < 3; tries++) {
            const has = await this.#ledger.money(key.pub);
            const missing = threads + this.#ledger.price() - has;
            if (missing <= 0n) return has;
            await this.#send('out', (price, stamp) => this.#wallet.unhide(this.#purse, key.pub, missing, price, stamp));
        }
        throw new Error('what this costs goes up all the time now. try it again later. your money is still yours');
    }

    // Hide all that this key has in the open, without the fee. Returns how much that is, or nothing if it isn't worth it.
    async #hide(key) {
        const has = await this.#ledger.money(key.pub);
        if (has <= this.#ledger.price()) return 0n;
        const fee = await this.#send('home', (price, stamp) => this.#wallet.hide(key, has - price, stamp));
        return has - fee;
    }

    // The key that has so many of this coin. The one for its market comes first.
    async #keyWith(id, tokens) {
        for (const key of [this.#wallet.marketKey(id), this.#wallet.key]) {
            if (await this.#ledger.coin(id, key.pub) >= tokens) return key;
        }
        throw new Error("this wallet doesn't have that many of this coin in one place");
    }

    // In private.
    pay(to, threads) {
        const address = readHidden(to);
        return this.#alone(() => this.#send('send', (price, stamp) => this.#wallet.payHidden(this.#purse, address, threads, price, stamp)));
    }

    // Do what a preview says. If it would get less than its limit, nothing changes hands, and got is zero. If there is a problem, the
    // trade is done, but the threads that are left aren't hidden yet.
    trade(id, { side, brings, least }) {
        const [ledger, isBuy] = [this.#ledger, side === 'buy'];
        return this.#alone(async () => {
            const own = this.#wallet.marketKey(id);
            const key = isBuy ? own : await this.#keyWith(id, brings);
            const before = await this.#fund(key, isBuy ? brings : 0n);
            const had = await ledger.coin(id, key.pub);
            const last = Math.max(0, ledger.turnNow()) + ON_ITS_WAY;
            const fee = await this.#send('order', (_, stamp) => (isBuy ? buy : sell)(key, id, brings, least, last, stamp), last);
            const got = isBuy ? await ledger.coin(id, key.pub) - had : await ledger.money(key.pub) - (before - fee);
            // The trade is done, whatever happens to the rest. What stays with the key can still be taken home later.
            const problem = await (same(key.pub, own.pub) ? this.#hide(key) : Promise.resolve()).then(() => null, (err) => err.message);
            return { got, problem };
        });
    }

    // Everybody sees who gets how many. Only the owner of this wallet knows whose key it was.
    sendCoin(id, to, tokens) {
        const address = readOpen(to);
        return this.#alone(async () => {
            const key = await this.#keyWith(id, amount(tokens));
            await this.#fund(key, 0n);
            await this.#send('send', (_, stamp) => sendCoin(key, id, address, tokens, stamp));
        });
    }

    // What came back from a market while nobody waited for it.
    takeHome(id) { return this.#alone(() => this.#hide(this.#wallet.marketKey(id))); }
}
"###;
