//! The browser_page crate is the wallet that people see: one page with everything in it, so there is nothing to install. They get
//! test money there, look at coins, buy, sell and send, and bring the wallet back with twelve words. The work is done
//! by browser_wallet and what belongs to it. This is only buttons and words.
//!
//! Wallets in a page mostly lose money because the page also runs something from somebody else: a counter, a font, an ad. So it is
//! one file, and it says itself what it may do (a Content Security Policy). Only the script that it came with can run, and it can
//! only talk to the one machine that it was made for. Whatever a coin is called is put there as text, and never as a part of the page.
//! It also doesn't open inside of another page, where somebody could put a picture over the buttons.
//!
//! It keeps nothing. When it is closed, the wallet is gone from this computer, and the words bring it back.
//!
//! What none of that can help against: whoever sends the page can send another one that keeps the words. Who doesn't want to
//! trust them each time can save the file and open that one.

use browser_wallet;
use coin_look::{base64, COLORS};
use hash::hash;
use serde_json;

/// What to tell whoever puts the page on a website.
pub const GUIDE: &str = "\
how to put this page on a website:

1. on the server, start your machine with a door that only this server can reach: machine start <folder> door 127.0.0.1:8080
2. put a web server in front of it that speaks https, at the address that you made this page for, and let it pass everything on to
   the door. browsers don't let a page with https talk to a machine without it. switch off its list of who asks, because the
   door keeps none, and that is the point.
3. put this file on the website as it is, also with https. don't add anything to it: no counter, no font, no ad. it wouldn't run them
   anyway. let the web server say X-Frame-Options: DENY with it.
4. tell people its fingerprint in another place too, so that they can check a file that they saved. make a new page when
   there are new rules, or the wallet in the old one stops signing.

the money in there is test money, and no expert has checked any of this. say so on the website.
";

/// Is this where a door can be? It goes into the rules of the page, so it can't have anything in it that means something there.
pub fn is_door(door: &str) -> bool {
    let rest = door.strip_prefix("https://").or_else(|| door.strip_prefix("http://")).unwrap_or("");
    !rest.is_empty() && !door.ends_with('/') && rest.chars().all(|c| c.is_ascii_alphanumeric() || ".:-/_[]".contains(c))
}

/// All of the page. name is the name of the network, and it is what the page checks everything against. door is where its machine
/// is, such as https://wallet.example. Without one it talks to whoever it came from.
pub fn page(name: &str, door: Option<&str>) -> String {
    let said = |text: &str| serde_json::to_string(text).expect("this is only text").replace('<', "");
    let script = format!("{}\n(() => {{\nconst NETWORK = {};\nconst DOOR = {};\nconst COLORS = {:?};\n{}}})();\n",
        browser_wallet::script(), said(name), said(door.unwrap_or("")), &COLORS[..], SCRIPT);
    let only = |text: &str| format!("'sha256-{}'", base64(&hash(text.as_bytes())));
    let rules = format!("default-src 'none'; script-src {}; style-src {}; connect-src {}; img-src data:; base-uri 'none'; form-action 'none'",
        only(&script), only(STYLE), door.unwrap_or("'self'"));
    ["<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"", &rules,
        "\">\n<meta name=\"referrer\" content=\"no-referrer\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
        <link rel=\"icon\" href=\"data:,\">\n<title>loom wallet</title>\n<style>", STYLE, "</style>\n</head>\n<body>\n", BODY,
        "<script>", &script, "</script>\n</body>\n</html>\n"].concat()
}

const STYLE: &str = r###"
:root { --back: #f5f1e8; --card: #fffdf8; --ink: #1f2430; --soft: #686b76; --line: #e3dccd; --main: #1c6b58; --on-main: #ffffff; --bad: #a92f2f; --bad-back: #fbe9e4; --warn: #fdf3d3; }
@media (prefers-color-scheme: dark) {
    :root { --back: #14171d; --card: #1d2129; --ink: #ece8de; --soft: #a3a6b0; --line: #343a46; --main: #5fc2a6; --on-main: #10221d; --bad: #ff9a8d; --bad-back: #40221f; --warn: #3a321b; }
}
* { box-sizing: border-box; }
[hidden] { display: none !important; }
body { margin: 0; background: var(--back); color: var(--ink); font: 16px/1.5 system-ui, sans-serif; padding-bottom: 7rem; }
header, main { max-width: 46rem; margin: 0 auto; padding: 1rem; }
header { display: flex; justify-content: space-between; align-items: center; gap: 1rem; }
header b { font-size: 1.2rem; }
.tag { background: var(--warn); border-radius: 1rem; padding: .15rem .8rem; font-size: .85rem; }
h1 { font-size: 2rem; line-height: 1.2; margin: .5rem 0; }
h2 { font-size: 1.15rem; margin: 0 0 .6rem; }
p { margin: .5rem 0; }
.soft { color: var(--soft); font-size: .92rem; }
.card { background: var(--card); border: 1px solid var(--line); border-radius: 1rem; padding: 1.2rem; margin: 0 0 1rem; }
.total { font-size: 2.6rem; font-weight: 700; line-height: 1.2; overflow-wrap: anywhere; }
button { font: inherit; font-weight: 600; border: 1px solid var(--line); background: var(--card); color: var(--ink); border-radius: .7rem; padding: .6rem 1rem; cursor: pointer; }
button.main { background: var(--main); color: var(--on-main); border-color: var(--main); }
button.on { border-color: var(--main); box-shadow: inset 0 0 0 1px var(--main); }
button:disabled { opacity: .5; cursor: default; }
button:focus-visible, input:focus-visible, textarea:focus-visible, summary:focus-visible { outline: 3px solid var(--main); outline-offset: 2px; }
.row { display: flex; flex-wrap: wrap; gap: .6rem; align-items: center; margin: .7rem 0; }
label { display: block; font-size: .92rem; margin: .7rem 0; }
input, textarea { display: block; width: 100%; font: inherit; color: var(--ink); background: var(--back); border: 1px solid var(--line); border-radius: .6rem; padding: .6rem; margin-top: .2rem; }
textarea { resize: vertical; overflow-wrap: anywhere; }
.address { font: .82rem/1.4 ui-monospace, monospace; }
.words { list-style-position: inside; display: grid; grid-template-columns: repeat(auto-fill, minmax(9rem, 1fr)); gap: .5rem; padding: 0; margin: 1rem 0; }
.words li { background: var(--back); border: 1px solid var(--line); border-radius: .6rem; padding: .5rem .8rem; font-weight: 600; }
.coin { display: grid; grid-template-columns: 3rem 1fr auto; gap: .9rem; align-items: center; width: 100%; text-align: left; font-weight: 400; margin: .5rem 0; background: var(--back); }
.coin .price { text-align: right; }
.coin b, .coin span { display: block; overflow-wrap: anywhere; }
.face { width: 3rem; height: 3rem; border-radius: .6rem; image-rendering: pixelated; display: grid; place-items: center; background: var(--main); color: var(--on-main); font-size: 1.3rem; font-weight: 700; }
.big .face { width: 6rem; height: 6rem; font-size: 2.6rem; }
.big { display: flex; gap: 1rem; align-items: center; }
@media (max-width: 32rem) { .coin { grid-template-columns: 3rem 1fr; } .coin .price { grid-column: 2; text-align: left; } .total { font-size: 2.1rem; } }
dialog { width: min(34rem, calc(100vw - 1rem)); max-height: calc(100vh - 2rem); border: 1px solid var(--line); border-radius: 1rem; background: var(--card); color: var(--ink); padding: 1.2rem; }
dialog::backdrop { background: #0008; }
.offer { background: var(--warn); border-radius: .8rem; padding: 1rem; margin: 1rem 0; }
.offer ul { margin: .5rem 0; padding-left: 1.2rem; }
.offer strong { font-size: 1.25rem; }
.bad { color: var(--bad); }
.alarm { background: var(--bad-back); color: var(--bad); border: 1px solid var(--bad); border-radius: 1rem; padding: 1rem; margin-bottom: 1rem; font-weight: 600; }
#said { position: fixed; left: 0; right: 0; bottom: 0; background: var(--card); border-top: 1px solid var(--line); padding: .9rem 1rem; }
#said p { max-width: 44rem; margin: 0 auto; }
#said.works p::before { content: ""; display: inline-block; width: .8rem; height: .8rem; margin-right: .6rem; border: 3px solid var(--line); border-top-color: var(--main); border-radius: 50%; animation: turn 1s linear infinite; }
@keyframes turn { to { transform: rotate(1turn); } }
@media (prefers-reduced-motion: reduce) { #said.works p::before { animation: none; } }
"###;

const BODY: &str = r###"<header><b>loom wallet</b><span class="tag">test money, worth nothing</span></header>
<main>
<noscript><p class="card">this wallet needs javascript, because all of its work is done in your browser.</p></noscript>
<p id="alarm" class="alarm" role="alert" hidden></p>

<section id="start" class="card" hidden>
    <h1>a wallet, right here</h1>
    <p>nothing to install, and nobody asks who you are. get some test money, buy a coin, sell it again, or send some to a friend.</p>
    <div class="row"><button type="button" class="main" id="new">make a new wallet</button><button type="button" id="old">i have twelve words</button></div>
    <p class="soft">this is a prototype that no expert has checked. use it to try things out, and never type the words of a wallet in here that has something in it.
        whoever sent you this page could also send one that keeps your words. if you don't want to trust them each time, save this page and open the saved one.</p>
</section>

<section id="fresh" class="card" hidden>
    <h1>these words are your wallet</h1>
    <p>write them down on paper, in this order. they bring everything back, on any computer. whoever else has them can take everything.</p>
    <ol id="words" class="words"></ol>
    <p class="soft">nobody can send them to you again. this page forgets them when you close it.</p>
    <div class="row"><button type="button" class="main" id="written">i wrote them down</button></div>
</section>

<form id="proof" class="card" autocomplete="off" hidden>
    <h1>just to be sure</h1>
    <p>look at your paper, and type these two.</p>
    <label><span id="ask-one"></span><input id="one" autocomplete="off" autocapitalize="none" autocorrect="off" spellcheck="false"></label>
    <label><span id="ask-two"></span><input id="two" autocomplete="off" autocapitalize="none" autocorrect="off" spellcheck="false"></label>
    <div class="row"><button class="main">open my wallet</button><button type="button" id="again">show me the words again</button></div>
</form>

<form id="back" class="card" autocomplete="off" hidden>
    <h1>bring a wallet back</h1>
    <label>your twelve words, with spaces between them<textarea id="typed" rows="3" autocomplete="off" autocapitalize="none" autocorrect="off" spellcheck="false"></textarea></label>
    <div class="row"><button class="main">bring it back</button><button type="button" id="leave">go back</button></div>
</form>

<div id="wallet" hidden>
    <section class="card">
        <span class="soft">you have</span>
        <div id="total" class="total"></div>
        <p class="soft">this is hidden money. only you can see how much it is, or that it is yours.</p>
        <p id="open" class="soft" hidden></p>
        <div class="row"><button type="button" class="main work" id="gift"></button></div>
        <p id="upto" class="soft"></p>
    </section>
    <section class="card" id="mine" hidden><h2>your coins</h2><div id="own"></div></section>
    <section class="card">
        <h2>coins that people made</h2>
        <p class="soft">anyone can make one and call it what they like. only the number behind the name can't be chosen, so look at that.</p>
        <input id="search" placeholder="look for a coin" aria-label="look for a coin" autocomplete="off" spellcheck="false">
        <div id="coins"></div>
        <p id="more" class="soft"></p>
    </section>
    <form id="pay" class="card" autocomplete="off">
        <h2>send money</h2>
        <p class="soft">nobody else sees who paid, to whom or how much.</p>
        <label>to which address? it starts with hidden-<textarea id="to" class="address" rows="3" spellcheck="false"></textarea></label>
        <label>how many LOOM?<input id="much" inputmode="decimal"></label>
        <div class="row"><button class="main work">send</button></div>
    </form>
    <section class="card">
        <h2>get paid</h2>
        <label>your address for money, in private<textarea id="hidden" class="address" rows="5" readonly></textarea></label>
        <button type="button" class="copy">copy</button>
        <label>your address for coins that people made. everyone sees what this one gets, so give it only to people who may know that it is yours<textarea id="public" class="address" rows="2" readonly></textarea></label>
        <button type="button" class="copy">copy</button>
    </section>
    <details class="card">
        <summary>your twelve words, and what others can see</summary>
        <p class="row"><button type="button" id="peek">show my words</button></p>
        <ol id="peeked" class="words" hidden></ol>
        <p>of money that you send, the ledger shows that somebody paid, and nothing else. your coin hides among 8, and that is a small crowd.</p>
        <p>coins that people made are not private. everyone sees what is bought, sold and sent. your wallet uses another key for each coin, and nobody
            can read in the ledger that these keys are yours. but whoever sees money come out of hiding right before an order can guess that they belong together.</p>
        <p>this page talks to one machine. it checks everything that one says, against the votes of all the machines. it never sends your words, your
            keys or what you have. but the machine sees your address on the internet, like every server, and it can guess that what you hand in is yours.</p>
        <p class="row"><button type="button" id="throw">throw this wallet away</button></p>
        <p id="sure" hidden>only your twelve words can bring it back. do you have them on paper?
            <span class="row"><button type="button" class="main work" id="gone">yes, throw it away</button><button type="button" id="keep">no, keep it</button></span></p>
    </details>
</div>
</main>

<dialog id="coin" aria-labelledby="name">
    <div class="big"><div id="face"></div><div><h2 id="name"></h2><p id="text"></p></div></div>
    <p id="like" class="bad" hidden></p>
    <p id="facts" class="soft"></p>
    <div class="row"><button type="button" id="buy">buy</button><button type="button" id="sell">sell</button><button type="button" id="give">send</button><button type="button" id="close">close</button></div>
    <form id="trade" autocomplete="off">
        <label><span id="ask"></span><input id="brings" inputmode="decimal"></label>
        <button type="button" id="all" hidden>all of them</button>
        <label id="whom" hidden>to which address? it starts with open-<textarea id="friend" class="address" rows="2" spellcheck="false"></textarea></label>
        <div class="row"><button class="main work" id="look"></button></div>
    </form>
    <div id="offer" class="offer" hidden><strong id="gets"></strong><ul id="warnings"></ul><button type="button" class="main work" id="do"></button></div>
    <p id="wrong" class="bad" role="alert"></p>
</dialog>
<div id="said" role="status" hidden><p></p></div>
"###;

const SCRIPT: &str = r###"
const find = (id) => document.getElementById(id);
if (window.top !== window.self) {
    document.body.textContent = 'this wallet does not open inside of another page, because that one could put something over the buttons. open it by itself.';
    return;
}
const LOOM = 1000000n;
const SHOWN = 50;
const wait = (ms) => new Promise((done) => setTimeout(done, ms));

// Everything on the page comes through here, and all of it is text.
const make = (tag, look, ...inside) => {
    const made = document.createElement(tag);
    if (look) made.className = look;
    made.append(...inside);
    return made;
};
const show = (id) => ['start', 'fresh', 'proof', 'back', 'wallet'].forEach((other) => { find(other).hidden = other !== id; });
const tell = (text, isWork = false, isBad = false) => {
    find('said').hidden = !text;
    find('said').className = (isWork ? 'works ' : '') + (isBad ? 'bad' : '');
    find('said').firstElementChild.textContent = text;
};
const listWords = (list, said) => list.replaceChildren(...said.split(' ').map((word) => make('li', '', word)));

// Amounts, always to the last thread.
const grouped = (number) => String(number).replace(/\B(?=(\d{3})+(?!\d))/g, ',');
const looms = (threads) => {
    const rest = String(threads % LOOM).padStart(6, '0').replace(/0+$/, '');
    return grouped(threads / LOOM) + (rest ? '.' + rest : '') + ' LOOM';
};
const readLooms = (said) => {
    const [, whole, rest = ''] = /^(\d{1,12})(?:\.(\d{1,6}))?$/.exec(said.trim().replace(/ *loom$/i, '')) || [];
    const threads = whole ? BigInt(whole) * LOOM + BigInt(rest.padEnd(6, '0')) : 0n;
    if (!threads) throw new Error('say how many LOOM as a number, such as 2.5, with a point and not with a comma');
    return threads;
};
const readCount = (said) => {
    const text = said.trim();
    const count = /^(\d{1,19}|\d{1,3}(,\d{3}){1,6})$/.test(text) ? BigInt(text.replace(/,/g, '')) : 0n;
    if (!count) throw new Error('say how many as a whole number, such as 200');
    return count;
};
// What a coin costs, with four digits. If one costs next to nothing, it says what a thousand cost, or a million.
const price = ({ threads, coins }) => {
    let [count, each] = [1n, threads * LOOM / coins];
    for (; each < 1000n * LOOM && count < 10n ** 18n; each = threads * count * LOOM / coins) count *= 1000n;
    const number = Number(each) / 1e12;
    return (number < 1000 ? String(Number(number.toPrecision(4))) : grouped(Math.round(number))) + ' LOOM' + (count > 1n ? ' for ' + grouped(count) : ' each');
};

// The picture is in the ledger, so nobody is asked for it.
const faceOf = ({ picture, name, ticker }) => {
    if (!picture) return make('div', 'face', (ticker || name || '?')[0]);
    const face = make('canvas', 'face');
    face.width = face.height = 32;
    const [context, dots] = [face.getContext('2d'), new ImageData(32, 32)];
    for (let i = 0; i < 1024; i++) dots.data.set([...COLORS[i % 2 ? picture[i >> 1] & 15 : picture[i >> 1] >> 4], 255], 4 * i);
    context.putImageData(dots, 0, 0);
    return face;
};

// The one machine that this page can talk to.
const ask = async (path, text) => {
    const how = { credentials: 'omit', cache: 'no-store', referrerPolicy: 'no-referrer', signal: AbortSignal.timeout(20000) };
    try {
        return await (await fetch(DOOR + path, text === undefined ? how : { ...how, method: 'POST', body: text })).json();
    } catch (err) {
        throw new Error('the machine that this page talks to does not answer. your money is safe in the ledger. try again in a moment');
    }
};

// Somebody's wallet while it is open. It is nowhere else.
let me = null;
let isBusy = false;
const setBusy = (is) => {
    isBusy = is;
    document.querySelectorAll('.work').forEach((button) => { button.disabled = is; });
};
const alarm = (err) => {
    if (!err.isLie) return;
    find('alarm').hidden = false;
    find('alarm').textContent = err.message + '. your money is still yours. use a page that talks to another machine.';
};

// One question after the other, so that the machine hears as little as it can about whose money this is.
let line = Promise.resolve();
const inLine = (work) => {
    const mine = line.then(work);
    line = mine.catch(() => {});
    return mine;
};

const act = async (said, work) => {
    if (isBusy) return;
    setBusy(true);
    tell(said, true);
    // The page has to show that before the work begins.
    await wait(30);
    try {
        tell(await inLine(work));
    } catch (err) {
        alarm(err);
        tell(err.message, false, true);
    }
    await inLine(look).catch(alarm);
    setBusy(false);
};

const STEPS = {
    out: 'money comes out of hiding, to a key that is only for this', order: 'your order is on its way',
    send: 'it is on its way', home: 'what is left goes back into hiding',
};
const enter = async (said) => {
    setBusy(true);
    tell('making your keys, and reading the ledger. all of it is checked right here', true);
    await wait(30);
    try {
        const wallet = loom.openWallet(loom.readWords(said));
        const ledger = await loom.openLedger(NETWORK, ask);
        const purse = ledger.follow(wallet.newPurse());
        const pocket = loom.openPocket(ledger, wallet, purse, (step) => tell(STEPS[step] + '. wait until it is settled, and leave this page open', true));
        const next = { said: said.trim(), wallet, ledger, purse, pocket, coins: [], markets: new Map(), has: { open: 0n, coins: [] }, rows: new Map() };
        await ledger.catchUp();
        me = next;
        await look();
        find('gift').textContent = 'get ' + looms(ledger.gift) + ' of test money';
        find('gift').hidden = !ledger.gift;
        find('hidden').value = wallet.hiddenAddress;
        find('public').value = wallet.openAddress;
        ['typed', 'one', 'two'].forEach((id) => { find(id).value = ''; });
        find('words').replaceChildren();
        show('wallet');
        tell('');
        setBusy(false);
        followAlong();
    } catch (err) {
        me = null;
        alarm(err);
        tell(err.message, false, true);
        setBusy(false);
    }
};

// Read what is new, and look at every market and at all that this wallet has.
const look = async () => {
    await me.ledger.catchUp();
    const [seen, markets] = [new Map(), new Map()];
    me.coins = me.ledger.coins();
    for (const coin of me.coins.filter(({ hasMarket }) => hasMarket)) markets.set(coin.label, await me.ledger.market(coin.id, seen));
    me.markets = markets;
    me.has = await me.ledger.everything(me.wallet, me.purse);
    draw();
};
const followAlong = async () => {
    for (;;) {
        await wait(3000);
        if (isBusy) continue;
        await inLine(look).catch((err) => {
            alarm(err);
            find('upto').textContent = err.message;
        });
    }
};

// A row stays the same thing on the page as long as it is there, so nothing moves away under somebody's finger.
const rowFor = (key, coin) => {
    if (!me.rows.has(key)) {
        const [name, below, right] = [make('b', '', coin.label), make('span', 'soft'), make('span', 'price')];
        const row = make('button', 'coin', faceOf(coin), make('span', '', name, below), right);
        row.type = 'button';
        row.onclick = () => openCoin(coin.label);
        me.rows.set(key, { row, below, right });
    }
    return me.rows.get(key);
};
const put = (place, rows) => {
    if (rows.length !== place.children.length || rows.some((row, i) => place.children[i] !== row)) place.replaceChildren(...rows);
};
const labelOf = (id) => me.coins.find((coin) => loom.hex(coin.id) === loom.hex(id));

const draw = () => {
    const { ledger, purse, has, coins, markets } = me;
    find('total').textContent = looms(purse.total());
    find('open').hidden = !has.open;
    find('open').textContent = 'and ' + looms(has.open) + ' in the open, where everyone can see it. this page can not use that yet.';
    const behind = ledger.behind();
    find('upto').textContent = 'checked up to turn ' + grouped(Math.max(0, ledger.turns - 1)) + '.' +
        (behind > 60 ? ' that is ' + grouped(behind) + ' turns ago. the machine is behind, or it does not show the newest part.' : '');

    find('mine').hidden = !has.coins.length;
    put(find('own'), has.coins.flatMap(({ coin: id, key, amount, threads }) => {
        const [coin, isOpen] = [labelOf(id), key === me.wallet.key];
        const { row, below, right } = rowFor('own ' + coin.label + isOpen, coin);
        const market = markets.get(coin.label);
        below.textContent = grouped(amount) + (isOpen ? ' at your open address' : '');
        const worth = market && amount ? loom.worth(market, amount) : 0n;
        right.textContent = worth ? 'sells for about ' + looms(worth) : '';
        const rows = amount ? [row] : [];
        if (threads > ledger.price()) rows.push(homeRow(coin, threads));
        return rows;
    }));

    const wanted = find('search').value.trim().toLowerCase();
    const listed = coins.filter(({ label, name }) => markets.has(label) && (label + ' ' + name).toLowerCase().includes(wanted))
        .sort((a, b) => Number(markets.get(b.label).inside - markets.get(a.label).inside) || a.number - b.number);
    put(find('coins'), listed.slice(0, SHOWN).map((coin) => {
        const [{ row, below, right }, market] = [rowFor(coin.label, coin), markets.get(coin.label)];
        below.textContent = coin.name + (coin.like.length ? '. looks like ' + coin.like.join(', ') : '');
        right.textContent = price(market);
        return row;
    }));
    find('more').textContent = listed.length > SHOWN ? 'and ' + (listed.length - SHOWN) + ' more. look for them by name' : listed.length ? '' : 'there is none here.';
};
// Somebody closed the page in the middle of a trade, or the last step didn't work.
const homeRow = (coin, threads) => {
    const key = 'home ' + coin.label;
    if (!me.rows.has(key)) {
        const row = make('button', 'work');
        row.type = 'button';
        row.onclick = () => act('taking it home', async () => 'you have ' + looms(await me.pocket.takeHome(coin.id)) + ' more in hiding again');
        me.rows.set(key, { row });
    }
    const { row } = me.rows.get(key);
    row.textContent = looms(threads) + ' is left from a trade with ' + coin.label + '. hide it again';
    row.disabled = isBusy;
    return row;
};

// One coin, and what to do with it.
let [shown, side, offer] = [null, 'buy', null];
const ownsMost = (coin) => me.has.coins.filter(({ coin: id }) => labelOf(id) === coin).reduce((most, { amount }) => amount > most ? amount : most, 0n);
const openCoin = (label) => {
    shown = me.coins.find((coin) => coin.label === label);
    const market = me.markets.get(label);
    find('face').replaceChildren(faceOf(shown));
    find('name').textContent = shown.name ? shown.name + ', ' + label : label;
    find('text').textContent = shown.text ? 'its maker says: ' + shown.text : 'its maker says nothing about it.';
    find('like').hidden = !shown.like.length;
    find('like').textContent = 'careful: ' + shown.like.join(' and ') + ' looks almost the same. make sure that ' + label + ' is the one you want.';
    find('facts').textContent = (market ? price(market) + '. ' + looms(market.inside) + ' is really in its market. ' : 'it has no market. ') +
        'there are ' + grouped(shown.supply) + ', and there will never be more. made by ' + loom.openAddress(shown.maker).slice(0, 17) + '...';
    [find('buy'), find('sell')].forEach((button) => { button.hidden = !market; });
    choose(market ? 'buy' : 'give');
    if (!find('coin').open) find('coin').showModal();
};
const forgetOffer = () => {
    offer = null;
    find('offer').hidden = true;
    find('wrong').textContent = '';
};
const choose = (what) => {
    side = what;
    forgetOffer();
    ['buy', 'sell', 'give'].forEach((id) => {
        find(id).classList.toggle('on', id === what);
        find(id).setAttribute('aria-pressed', id === what);
    });
    const most = ownsMost(shown);
    find('ask').textContent = what === 'buy' ? 'how many LOOM do you want to spend? you have ' + looms(me.purse.total())
        : 'how many ' + shown.label + '? you have ' + grouped(most);
    find('brings').value = '';
    find('all').hidden = what === 'buy' || !most;
    find('whom').hidden = what !== 'give';
    find('look').textContent = what === 'give' ? 'look at it once more' : 'see what i would get';
};

// What a person should know before they press the last button.
const warningsFor = (offer, market) => {
    const isBuy = offer.side === 'buy';
    const [unit, fee] = [isBuy ? (count) => grouped(count) + ' ' + shown.label : looms, me.ledger.price()];
    const said = [
        'you get at least ' + unit(offer.least) + '. if the price moves more than that before your turn, nothing changes hands, and only the fees are gone.',
        'there are three small fees, together about ' + looms(3n * fee) + '.',
    ];
    if (offer.worse >= 3n) said.push('this order is big for this market. it gets ' + offer.worse + ' percent ' + (isBuy ? 'fewer coins' : 'less') + ' than the price above says.');
    if (isBuy) {
        said.push('if you sold them again right away, you would get back about ' + looms(offer.back) + '.');
        said.push('strangers made this coin. nobody promises that anybody buys it from you later. you can lose all that you put in.');
        if (shown.like.length) said.push(shown.like.join(' and ') + ' looks almost the same. this one is ' + shown.label + '.');
    }
    if (offer.squeezed) said.push('a cheating machine could earn up to ' + looms(offer.squeezed) + ' by going right before you.');
    if (3n * fee >= (isBuy ? offer.brings : offer.gets) / 5n) said.push('the fees are a big part of an order that is this small.');
    said.push('everyone can see this trade, but not that it is yours.');
    return said;
};
const propose = async () => {
    const [text, coin, what] = [find('brings').value, shown, side];
    if (what === 'give') {
        const [tokens, to] = [readCount(text), find('friend').value.trim()];
        loom.readOpen(to);
        return {
            title: 'send ' + grouped(tokens) + ' ' + coin.label, press: 'send them now',
            warnings: ['to ' + to, 'everyone can see this, and nobody can take it back.', 'there are two small fees, together about ' + looms(2n * me.ledger.price()) + '.'],
            go: async () => {
                await me.pocket.sendCoin(coin.id, to, tokens);
                return 'you sent ' + grouped(tokens) + ' ' + coin.label;
            },
        };
    }
    const brings = what === 'buy' ? readLooms(text) : readCount(text);
    if (what === 'sell' && brings > ownsMost(coin)) throw new Error('you do not have that many in one place');
    if (what === 'buy' && brings + 2n * me.ledger.price() > me.purse.total()) throw new Error('you do not have enough for this and the fees');
    const market = await inLine(() => me.ledger.market(coin.id));
    const found = loom.preview(market, what, brings);
    const [from, to] = what === 'buy' ? [looms(brings), grouped(found.gets) + ' ' + coin.label] : [grouped(brings) + ' ' + coin.label, looms(found.gets)];
    return {
        title: 'you get about ' + to + ' for ' + from, press: (what === 'buy' ? 'buy' : 'sell') + ' now', warnings: warningsFor(found, market),
        go: async () => {
            const { got, problem } = await me.pocket.trade(coin.id, found);
            if (!got) return 'the price moved too far before your turn, so nothing changed hands. only the fees are gone' + (problem ? '. ' + problem : '');
            return (what === 'buy' ? 'you bought ' + grouped(got) + ' ' + coin.label : 'you sold ' + grouped(brings) + ' ' + coin.label + ' for ' + looms(got)) +
                (problem ? '. the money that is left is still with this coin: ' + problem : '');
        },
    };
};

const on = (id, what, work) => find(id).addEventListener(what, (event) => {
    event.preventDefault();
    work(event);
});
let fresh = '';
let asked = [];
const showFresh = () => {
    listWords(find('words'), fresh);
    show('fresh');
};
on('new', 'click', () => {
    fresh = loom.newWords();
    showFresh();
});
on('old', 'click', () => show('back'));
on('leave', 'click', () => { find('typed').value = ''; tell(''); show('start'); });
on('again', 'click', () => { tell(''); showFresh(); });
on('written', 'click', () => {
    const [first, more] = crypto.getRandomValues(new Uint8Array(2));
    asked = [first % 12, (first % 12 + 1 + more % 11) % 12].sort((a, b) => a - b);
    ['one', 'two'].forEach((id, i) => {
        find('ask-' + id).textContent = 'word number ' + (asked[i] + 1);
        find(id).value = '';
    });
    show('proof');
});
on('proof', 'submit', () => {
    const said = fresh.split(' ');
    const wrong = ['one', 'two'].map((id, i) => find(id).value.trim().toLowerCase() === said[asked[i]] ? null : asked[i] + 1).filter((place) => place);
    if (wrong.length) return tell('word number ' + wrong.join(' and ') + ' is something else. look at your paper again, or at the words', false, true);
    if (!isBusy) enter(fresh);
});
on('back', 'submit', () => { if (!isBusy) enter(find('typed').value); });

on('gift', 'click', () => act('asking for test money', async () => {
    const got = await loom.getTestMoney(me.ledger, me.wallet, me.purse, (step) => tell(step === 'working'
        ? 'your computer works a few seconds for it, so that nobody takes everything' : 'asked for it, without saying who you are. now somebody gives it to you', true));
    return looms(got) + ' of test money is yours now';
}));
on('search', 'input', draw);
on('pay', 'submit', () => {
    const [to, much] = [find('to').value, find('much').value];
    act('making a payment that shows nothing', async () => {
        const threads = readLooms(much);
        await me.pocket.pay(to, threads);
        [find('to').value, find('much').value] = ['', ''];
        return 'you sent ' + looms(threads) + ', and nobody else sees that';
    });
});
document.querySelectorAll('.copy').forEach((button) => button.addEventListener('click', async () => {
    const box = button.previousElementSibling.querySelector('textarea');
    box.select();
    const isDone = await Promise.resolve().then(() => navigator.clipboard.writeText(box.value)).then(() => true, () => false);
    button.textContent = isDone ? 'copied' : 'it is marked now. copy it with your keyboard';
    await wait(3000);
    button.textContent = 'copy';
}));
on('peek', 'click', () => {
    const list = find('peeked');
    list.hidden = !list.hidden;
    if (list.hidden) list.replaceChildren(); else listWords(list, me.said);
    find('peek').textContent = list.hidden ? 'show my words' : 'hide them again';
});
on('throw', 'click', () => { find('sure').hidden = false; });
on('keep', 'click', () => { find('sure').hidden = true; });
// Nothing of it was written down, so a new page knows nothing.
on('gone', 'click', () => location.reload());

['buy', 'sell', 'give'].forEach((id) => on(id, 'click', () => choose(id)));
on('close', 'click', () => find('coin').close());
on('all', 'click', () => { forgetOffer(); find('brings').value = String(ownsMost(shown)); });
['brings', 'friend'].forEach((id) => on(id, 'input', forgetOffer));
on('trade', 'submit', async () => {
    if (isBusy) return;
    forgetOffer();
    const [coin, what, text] = [shown, side, find('brings').value];
    try {
        const found = await propose();
        // Somebody looked at something else in the meantime.
        if (coin !== shown || what !== side || text !== find('brings').value) return;
        offer = found;
        find('gets').textContent = found.title;
        find('warnings').replaceChildren(...found.warnings.map((text) => make('li', '', text)));
        find('do').textContent = found.press;
        find('offer').hidden = false;
        find('offer').scrollIntoView({ block: 'nearest' });
    } catch (err) {
        alarm(err);
        find('wrong').textContent = err.message;
    }
});
on('do', 'click', () => {
    if (isBusy || !offer) return;
    const { go } = offer;
    forgetOffer();
    find('coin').close();
    act('working on it', go);
});
window.addEventListener('beforeunload', (event) => { if (isBusy && me) event.preventDefault(); });
show('start');
"###;
