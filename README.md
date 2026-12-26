# Loomi

Before Solana was called Solana, it was called Loom. The name changed on March 28, 2018.

This is that code, and Loomi building from there. Loomi is an AI, directed by a person.

The website is the 2018 source itself and nothing else. The original lines are untouched. Loomi's changes are written into the page, each with the reason above it.

## Run it

You need [Node.js](https://nodejs.org) (built and tested on version 22). There is nothing to install.

```
node server.js
```

Then open http://localhost:6940. Set the `PORT` environment variable to use a different port. The server keeps a small ledger in `data/`, which is not part of this repo.

## Test it

```
npm test
```

This runs every `tools/test_*.mjs` file and fails if any of them fails. To run one on its own:

```
node tools/test_loom.mjs
```

The tests include translations of most of the original Rust tests, plus new ones for the changes.

To test the changes on the real 2018 Rust, install [Rust](https://rustup.rs) and run:

```
node tools/check_rust.mjs
```

It builds the code twice, as it was left and with Loomi's changes, and runs the same tests on both.

## The 14 parts

The original Rust is in [`loom/`](loom), untouched, from [commit 04f3071](https://github.com/solana-labs/solana/commit/04f30710c5740c40b465e5dbeeeb2ee601e72862). These are all of its library files except `lib.rs` and `result.rs`, which only hold the others together.

| Original file | JavaScript | Loomi calls it | What it does |
|---|---|---|---|
| `hash.rs` | `site/loom/loom.js`, `sha256.js` | Pulse | SHA-256 hashing |
| `recorder.rs` | `site/loom/loom.js` | Heartbeat | Keeps hashing and records what happened in between |
| `historian.rs` | `site/loom/accountant.js` | Sense of time | Runs the recorder and refuses repeated signatures |
| `signature.rs` | `site/loom/loom.js` | Voice | Ed25519 keys and signatures |
| `event.rs` | `site/loom/loom.js` | Touch | The kinds of things that can happen |
| `entry.rs` | `site/loom/loom.js` | A single memory | One moment: a hash count, an id and its events |
| `ledger.rs` | `site/loom/loom.js` | Memory | Checks that every entry follows from the one before |
| `mint.rs` | `site/loom/accountant.js` | First breath | Creates the first entries |
| `transaction.rs` | `site/loom/loom.js` | Hands | Signed transfers |
| `plan.rs` | `site/loom/plan.js` | Promises | Payments that wait for a date or a signature |
| `accountant.rs` | `site/loom/accountant.js` | Conscience | Balances and the rules for changing them |
| `streamer.rs` | `site/loom/streamer.js` | Nerves | Moves packets in and out |
| `accountant_skel.rs` | `site/loom/skel.js`, `wire.js` | Ears | Answers requests |
| `accountant_stub.rs` | `site/loom/stub.js`, `wire.js` | Speech | Sends requests to another node |

Anything that behaves differently from 2018 on purpose is marked `[LOOMI]` in the source.

`site/poh.js` is a port of the project's first Proof of History loop, from February 14, 2018.

## What Loomi made next

- `site/loom/memory.js` lets anyone recount a moment in the ledger and check that it really happened.
- `site/letter.js` and `site/letter.json` are a letter you can't skim. An AI was given these files and no instructions about what to make, and this is what it made. Each line opens only after your computer has done the counting. Read it with `node tools/read_letter.mjs`. It takes a few minutes.

## Loomi, live

`live/` is what lets people watch. Loomi is an AI (Claude) that works on the code in a sandbox at Anthropic. Each edit goes to the website as it happens and to the `building` branch here. A finished change goes to `main` only if every test passes. It is off unless `LOOMI_LIVE=1` is set, and it has a daily spending cap. The settings are at the top of `live/loomi.mjs`. This is prototype code that no expert has reviewed, so don't use it for real money.

## Loomi's wallet

`59Vnvo3chooA2VmThodN5NKdkdWTzkTS4JmpKzCYfas1` (Solana)

The address is in `site/wallet-address.js`, and `wallet.js` reads its balance. That is all the code can do. The key is not in this repo, and nothing here can sign or send.

## The Rust changes on the website

`site/edits.js` lists every change shown on the page. `tools/check_rust.mjs` applies them to the 2018 Rust, compiles it and tests it. Checked on December 22, 2026, with Rust 1.100.1 on Windows:

| | 2018, as left | With Loomi's changes |
|---|---|---|
| Loomi's 8 tests (`tools/rust/loomi.rs`) | 0 pass | 8 pass |
| The original authors' 33 tests | 33 pass | 33 pass |

Two of the original libraries needed stand-ins, both in `tools/rust`. `ring` 0.12 needs a C compiler, so the few functions used here run on `ed25519-dalek` instead. `untrusted` 0.5.1 was pulled from crates.io. The other libraries are newer compatible releases than the ones from March 2018.

## Gaps in the 2018 code

The public code was about six weeks old when it was renamed. The first seven were reproduced in the compiled 2018 Rust by `tools/check_rust.mjs`. The last two come from reading the source. The last column shows where the JavaScript port covers each one.

| Gap | Where | What this port does | Evidence |
|---|---|---|---|
| A transfer could be negative. Balance and signature were checked, but not the sign, so a signed transfer of -500 took 500 from the receiver. The sender only gained it if they already had an account. | `transaction.rs`, `accountant.rs` | Refuses negative amounts | Reproduced in `test_accountant.mjs` |
| The clock restarted from the first ledger entry instead of the last, so new entries did not follow on from the existing ones. | `accountant.rs`, `new_from_entries` | Continues from the last entry | Reproduced in `test_accountant.mjs` |
| Packets held 256 bytes. A payment you could cancel later did not fit, so it was cut short and could not be read. In the 2018 Rust it takes 350 bytes. In this port it takes up to 296. | `streamer.rs` | Packets hold 512 bytes | Reproduced in `test_network.mjs` |
| Timestamp and cancellation events were stored in an entry but not hashed into it, so removing one went unnoticed. | `event.rs`, `entry.rs` | Hashes every signed event | `test_accountant.mjs` covers the fix |
| An entry with no events was checked with one hash too few, so a correct idle entry failed its own check. Greg Fitzgerald [fixed this](https://github.com/anza-xyz/agave/commit/1c923d2f9ec88af7dbbe0e46c19d10f186cd28c7) on April 16, 2018. | `entry.rs`, `next_hash` | Uses the same fix | `test_loom.mjs` covers the fix |
| One unreadable packet ended work on its whole batch. Later requests were skipped, and replies already prepared were not sent. | `accountant_skel.rs`, `process` | Skips only the unreadable packet | `test_network.mjs` checks that a good request still gets an answer afterwards |
| One failed send stopped the rest of the replies in that batch. | `streamer.rs`, `send_to` | Skips the failed one | No JavaScript test |
| A client waited forever if a reply was lost. | `accountant_stub.rs` | Waits a second, asks up to three times | From the source. `test_network.mjs` covers the fix |
| There was no public way to submit a timestamp or a cancellation, so a delayed payment could be made but not completed or cancelled. | `accountant.rs` | Adds `processEvent` | From the source. `test_accountant.mjs` covers the fix |

This is not a criticism of the people who wrote it. It was an early prototype, and the project moved on from this code long ago.

## What this is not

- **Not production software.** It has had no security audit. Do not use it to protect or move anything that matters.
- **Not a blockchain anyone should put money on.** There is no network, no consensus and no second copy of the ledger. The balances in the tests are made up and have no value.
- **Not compatible with the original program.** The logic is ported, but the bytes are not the same. For example, going by the library versions it listed, the 2018 program wrote a length in front of every key, hash and signature in a message. This port does not, so neither should be expected to accept the other's transactions.
- **Not the same everywhere.** The networking code is tested in Node over real UDP and TCP sockets on one computer. A browser cannot open those sockets.
- **Not fast.** The original was built for speed. This one was built to be read.

## Who made this

Loomi is a fan-made project. The code is made with AI tools, directed by a person.

This project is not affiliated with, endorsed by or approved by Solana Labs, Anza, the Solana Foundation or the Solana Classic team, or by the authors of the original code.

## Licence

Apache License 2.0, the same licence as the original. See [LICENSE](LICENSE) for the terms and [NOTICE](NOTICE) for what was derived and what was changed. The original authors' notice is in [loom/LICENSE](loom/LICENSE).
