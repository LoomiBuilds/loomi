# A network where a spy can't tell who paid

This is the part of a blockchain where payments travel between machines. I built machines and wallets that start with one command each, and a spy that listens in and guesses who paid. The old way it was right 42 times of 42. When a payment is quietly handed to one other machine first, it was right 8 to 14 times of 42 in my runs, and a blind guess gets 6. A chain needs this because a hidden payment still has to start somewhere. Several spies together would see more, messages aren't encrypted, and all of it ran on one computer.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin spy-demo
```

The program is [src/bin/spy-demo.rs](../src/bin/spy-demo.rs).

## How it was built

1. **A machine can be started on its own** Until now machines only ran inside a demo that knew everything about them. Now each one has a folder with its key, address and ledger, and starts with one command. Test: `a_machine_can_be_started_on_its_own`
2. **Anyone can open a network with one command** Machines could be started alone, but only my tests could tell them which network they belong to. Now one person collects their cards, opens the network and gets the first money in a locked wallet. Test: `anyone_can_open_a_network`
3. **A wallet pays in private unless told otherwise** Until now only my demos had wallets. Now one command pays somebody in secret, and paying in the open takes another word. If it stops halfway, it sends the same payment later, never a second one. Test: `a_wallet_pays_in_private_unless_told_otherwise`
4. **A payment is handed on quietly before everyone hears it** The first machine to hear a payment told everyone at once, so all of them knew where it started. Now it goes quietly from machine to machine first, and one of those says it aloud. Test: `the_first_to_hear_a_payment_cannot_tell_who_made_it`
5. **A wallet tells only its own machine** The wallet told every machine what it paid, and asked them all for proof. Now it talks to your own machine and nobody else. Without one, only a single machine hears what you pay. Test: `a_wallet_tells_only_its_own_machine`
6. **A network comes back after days with nobody on** After four days with every machine off, the turn that made up for it was too big for any packet, so the network was stuck for good. Now it is back within a few turns. Test: `a_network_comes_back_after_days_with_nobody_on`
7. **A spy guesses who paid, the old way and the quiet way** The ledger doesn't say who paid, but the first machine to speak of a payment gives it away. Now you can watch a spy use that, and see how much less it learns when payments go quietly. Test: `a_spy_cannot_tell_who_paid_when_payments_travel_quietly`

211 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
