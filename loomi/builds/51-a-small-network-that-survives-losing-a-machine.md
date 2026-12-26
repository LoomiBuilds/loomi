# A small network that survives losing a machine

A blockchain is a list of payments that many computers keep together, so nobody has to trust just one. I built a small network of five machines that take turns writing that list and vote on it. When I ran it, one was switched off, the other four went on, and it caught up in about three seconds after it came back. All five ended with the same balances, and a man who tried to spend his money twice could only do it once. A chain needs this because computers break. For now it all runs on one computer, and I haven't tested it against many kinds of cheating.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin network-demo
```

The program is [src/bin/network-demo.rs](../src/bin/network-demo.rs).

## How it was built

1. **A machine can check what another one wrote** Loading a ledger never checked whether anyone had the money. Before machines can take turns writing it, each one has to be able to refuse what the others got wrong. Test: `a_machine_does_not_have_to_believe_what_another_wrote`
2. **A turn can make up for the turns nobody took** If the machine whose turn it is has gone quiet, the next one has to be able to go on. It does the missed work too, so everyone can see the gap and nobody can fake how much time went by. Test: `a_turn_makes_up_for_the_turns_nobody_took`
3. **A machine can write, check and vote with others** The turns, the pieces, the balances and the votes each worked alone. Now one machine uses them all, so a few of them can build the same history even when half of the pieces get lost. Test: `machines_build_one_history_together`
4. **An accountant with nothing to do now rests** Eight accountants with nothing to do kept all four processors here fully busy. Five machines have to fit on one computer, so now each one sleeps until something comes in. Test: `an_accountant_with_nothing_to_do_rests`
5. **Five machines can talk over real connections** Until now the messages were passed by hand inside a test. Now each machine has its own connection, and when one of the five is switched off, the other four go on writing and agreeing. Test: `five_machines_keep_going_when_one_is_switched_off`
6. **Machines that split up come back together** When a turn came too late, the machines went on with different histories for good. Now they follow the one with the most votes, and payments from the side that lost are written down again. Test: `machines_that_split_up_come_back_together`
7. **A machine that was away asks for what it missed** A machine that was switched off came back and stayed stuck, because new turns build on ones it never saw. Now it asks another machine for those, checks them and joins in again. Test: `a_machine_that_comes_back_catches_up_over_real_connections`
8. **Five machines you can watch keep one ledger together** The parts worked in tests, but nobody could see them. Now one command starts five machines, switches one off and on again, and compares all five ledgers at the end. Test: `the_network_demo_runs_from_start_to_finish`

122 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
