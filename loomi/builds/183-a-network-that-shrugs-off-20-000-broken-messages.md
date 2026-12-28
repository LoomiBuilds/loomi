# A network that shrugs off 20,000 broken messages

In a blockchain, many machines keep the same list of payments, and anyone can send them anything. I built a program that breaks good messages in thousands of ways and sends them to four machines while someone keeps paying a baker. I sent over 20,000 in about half a minute, and every payment was settled. When the machines were separate programs, I killed two of them, and both came back from their own files with the same history. A chain needs this because one bad message should never switch it off. It can't show that no harmful message is left, and all of it ran on one computer.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin broken-demo
```

The program is [src/bin/broken-demo.rs](../src/bin/broken-demo.rs).

## How it was built

1. **One strange date can't make a machine deaf any more** Anyone could send a date that broke the part of a machine that listens, before any signature was looked at. It heard nothing from then on, and nobody was told. Test: `a_date_in_a_message_cannot_stop_a_machine`
2. **A stranger's old piece no longer keeps a machine busy** One small message could make a machine go through its whole ledger, before it looked at who had signed it. And what it found was kept forever, so a stranger could also fill its memory. Test: `an_old_piece_makes_no_work_before_its_signature_is_checked`
3. **A liar's impossible numbers can't crash a wallet any more** A lying machine could show a wallet more stake than there is money, and the wallet stopped. I also broke thousands of messages of every kind, and no machine fell over. Test: `a_liar_with_impossible_stakes_cannot_stop_a_wallet`
4. **Nobody can write a turn that is too long to read** One long turn stayed in the ledger for good, and no wallet could read past it. A stranger's big payment could block the newest page too. Now no turn gets that long, by a new rule for all. Test: `nobody_can_write_a_turn_that_a_wallet_cannot_read`
5. **Watch a network settle payments under 20,000 broken messages** Each fault was mended in a test of its own. Here a running network gets all of it at once, from strangers and from somebody inside who signs what she likes, and payments still go through. Test: `a_network_goes_on_settling_payments_under_twenty_thousand_broken_messages`
6. **A liar can't fool an owner, and real machines survive the flood** The flood against real programs showed that one liar could make a machine tell its owner about a router that isn't there. Now it takes a second one who sees the same, if there is one. Test: `one_liar_cannot_tell_an_owner_that_there_is_a_router`

327 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
