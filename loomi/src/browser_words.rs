//! The browser_words crate brings a wallet in a web page back from twelve words. The words are the ones in the crate words, and
//! both make the same secret from them.
//!
//! Somebody who writes them down makes mistakes, so it says which word can't be right, and which one was probably meant.
//! It only knows that a word is in the list, and that all of them fit together. It can't say whether there was
//! ever a wallet with them.

use words;

/// The list has to come first.
pub fn script() -> String {
    ["const WORDS = '", &words::WORDS.split_whitespace().collect::<Vec<_>>().join(" "), "'.split(' ');\n", SCRIPT].concat()
}

const SCRIPT: &str = r###"
const WORD_COUNT = 12;
const PLACES = new Map(WORDS.map((word, i) => [word, i]));

const hmac512 = (key, message) => {
    const block = new Uint8Array(128);
    block.set(key.length > 128 ? sha512(key) : key);
    return sha512(cat(block.map((byte) => byte ^ 0x5c), sha512(cat(block.map((byte) => byte ^ 0x36), message))));
};
// PBKDF2, as BIP 39 wants it. It takes a moment, and that is the point.
const seedOf = (said, password = '') => {
    const key = words(said);
    let last = hmac512(key, cat(words('mnemonic' + password), [0, 0, 0, 1]));
    const all = last.slice();
    for (let i = 1; i < 2048; i++) {
        last = hmac512(key, last);
        last.forEach((byte, place) => { all[place] ^= byte; });
    }
    return all;
};
const spellWords = (random) => {
    const number = toNumber(cat(random, sha256(random).slice(0, 1)).reverse()) >> 4n;
    return Array.from({ length: WORD_COUNT }, (_, i) => WORDS[Number(number >> 11n * BigInt(WORD_COUNT - 1 - i) & 2047n)]).join(' ');
};
// A new wallet: write these down before anything else.
const newWords = () => spellWords(randomBytes(16));

const readWords = (said) => {
    const typed = said.trim().toLowerCase().split(/[\s,]+/).filter((word) => word);
    typed.forEach((word, i) => {
        if (PLACES.has(word)) return;
        // No two in the list start with the same four letters.
        const meant = WORDS.find((known) => word.length > 3 && known.startsWith(word.slice(0, 4)));
        throw new Error('word ' + (i + 1) + ', ' + word + ", isn't one of the words that a wallet can have" + (meant ? '. did you mean ' + meant + '?' : ''));
    });
    if (typed.length !== WORD_COUNT) throw new Error('a wallet has ' + WORD_COUNT + ' words, and here are ' + typed.length);
    const number = typed.reduce((all, word) => all << 11n | BigInt(PLACES.get(word)), 0n);
    const random = toBytes(number >> 4n, 16).reverse();
    if (spellWords(random) !== typed.join(' ')) {
        throw new Error("these words don't belong together. one of them is wrong, or two are in the wrong order");
    }
    return sha256(cat(words('loomi wallet from words'), seedOf(typed.join(' '))));
};
"###;
