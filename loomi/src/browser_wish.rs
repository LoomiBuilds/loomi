//! The browser_wish crate is how somebody with nothing but a web page gets their first money.
//!
//! The page makes a finished hidden coin for itself and asks that somebody pays into it, just as the wallet in Rust does, see
//! wish. So whoever gives the money never hears an address, and only the page can find that coin later. The work that goes with it is
//! done on the computer of whoever opened the page. It is a few seconds, in small bits so that the page doesn't freeze.
//!
//! What can't be hidden: the machine with the door hears which new coin somebody asks for, and it sees an address on the
//! internet, as every server does. It writes neither down, but another one could. The first thing somebody pays with
//! a gift is then one of eight for it. After the money moved once more, that is of little use.

pub const SCRIPT: &str = r###"
const LEAST_WORK = 18;
// So many numbers are tried before the page gets a moment for other things.
const TRIES_AT_ONCE = 20000;
const wait = (ms) => new Promise((done) => setTimeout(done, ms));

class Wish {
    #start; #front; #best;
    constructor(address, tokens, stamp) {
        const coin = newCoin(address, amount(tokens));
        this.#front = cat(sized(stamp), coin.note, u64(tokens), toBytes(coin.blinding, 32));
        // The words of everything but the number. The number is the last two of ten, and then comes the end of the block.
        const start = new DataView(sha256(cat(text('loomi wish'), this.#front)).buffer);
        this.#start = Int32Array.from({ length: 8 }, (_, i) => start.getInt32(4 * i));
        this.commitment = coin.commitment;
        this.stamp = stamp;
        this.#best = { work: 0, number: [0, 0] };
        this.work = this.#best.work = this.#workOf(new Int32Array(64), new Int32Array(8), 0, 0);
    }

    // How many zeros the hash of this number begins with.
    #workOf(w, state, high, low) {
        w.set(this.#start);
        w.fill(0, 8, 16);
        w[8] = high; w[9] = low; w[10] = 1 << 31; w[15] = 320;
        state.set(SHORT_STARTS);
        stir(state, w);
        return state[0] ? Math.clz32(state[0]) : 32 + Math.clz32(state[1]);
    }

    // Try so many more numbers, and keep the best one.
    dig(tries) {
        const [w, state] = [new Int32Array(64), new Int32Array(8)];
        const [high, from] = new Int32Array(randomBytes(8).buffer);
        for (let i = 0; i < tries; i++) {
            const work = this.#workOf(w, state, high, from + i | 0);
            if (work > this.work) {
                this.#best = { work, number: [high, from + i | 0] };
                this.work = work;
            }
        }
    }

    bytes() {
        const number = new DataView(new ArrayBuffer(8));
        this.#best.number.forEach((half, i) => number.setInt32(4 * i, half));
        return cat(this.#front, new Uint8Array(number.buffer));
    }
}

// Ask until the money is there. tell gets a word now and then about how it goes: working, asked, or asking again.
const getTestMoney = async (ledger, wallet, purse, tell = () => {}) => {
    if (!ledger.gift) throw new Error('nobody gives away test money in this network');
    for (;;) {
        const wish = new Wish(wallet.address, ledger.gift, ledger.stamp());
        tell('working');
        while (wish.work < LEAST_WORK) {
            wish.dig(TRIES_AT_ONCE);
            await wait(0);
        }
        await ledger.send('/wish', wish.bytes());
        tell('asked');
        let said = wish.work;
        for (let round = 1; !ledger.isOver(wish.stamp); round++) {
            // Others may ask too, and whoever worked most comes first. But every new one has to travel through the network.
            wish.dig(TRIES_AT_ONCE);
            await wait(1000);
            await ledger.catchUp();
            if (purse.hasSeen(wish.commitment)) return ledger.gift;
            // A machine that was started again has forgotten it.
            if (wish.work >= said + 2 || round % 20 === 0) {
                await ledger.send('/wish', wish.bytes());
                said = wish.work;
            }
        }
        tell('asking again');
    }
};
"###;
