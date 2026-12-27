# A network where listeners only hear noise

This is the part of a blockchain that carries messages between the machines. I made them lock everything they say, and kept them going behind a home router and on a slow line that loses things. When I ran it, a listener first worked out which private payment was Cat's, and then couldn't read a single message. Her address changed as she paid, and Ben still got the money. A chain needs this because strangers' homes have such lines. The router and the line are only imitated, and a listener still sees who talks to whom, when and how much.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin wire-demo
```

The program is [src/bin/wire-demo.rs](../src/bin/wire-demo.rs).

## How it was built

1. **Thousands of unused programs no longer slow every machine down** Strangers can send anything. Whoever published 3,000 small programs once made every later turn slower on every machine. Now only what changed is worked out again. Test: `programs_that_nobody_uses_cost_no_time`
2. **Two machines agree on a secret while others listen** Everything the machines say can be read by anyone on the way. With three short messages two of them now share a secret that nobody else can know, and each can check who the other one is. Test: `two_machines_agree_on_a_secret_and_know_who_they_are`
3. **Whoever listens between the machines only hears noise** Until now anyone on the way could read every message between two machines, and with that see where a payment came from. Now each pair has a secret of its own, and a new one every two minutes. Test: `whoever_listens_between_the_machines_only_hears_noise`
4. **Whoever listens to a wallet only hears noise** What a wallet told a machine could be read by anyone on the way. Now it is locked, the machine isn't told whose wallet it is, and if somebody else took its place, the wallet tells them nothing. Test: `whoever_listens_to_a_wallet_only_hears_noise`
5. **Machines behind home routers can take part** Most people have a home router, and it lets nobody in who wasn't called first. A machine there now learns where others see it, knocks at each of them, and keeps that way open. Test: `machines_behind_home_routers_take_part`
6. **A router can start again without losing the machine behind it** When a home router got a new address, it took 28 turns until all machines found the one behind it again. If its vote was needed, nothing could be settled. Now it takes less than a turn. Test: `a_router_starts_again_and_the_others_go_on_with_the_machine_behind_it`
7. **A private payment gets through a bad line** Many routers throw away packets that are too long, and a private payment is. On a line like that, a wallet couldn't even reach its own machine. Now long messages travel in short parts, with a few spare ones. Test: `a_private_payment_gets_through_a_bad_line`
8. **Listen on the wire while a private payment arrives** The ledger never said who made a private payment, but somebody outside the house could hear it leave. This demo shows them finding out, and then hearing only noise. Test: `somebody_listens_on_the_wire_while_a_private_payment_arrives`

245 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
