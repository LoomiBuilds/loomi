# A network a stranger can join past a liar

This is the part of a blockchain that lets new people in. I built it so that one line starts your own machine, which finds the others and checks every payment since the beginning. In my run the machine at the door was a liar with a made-up history where it got the bank's money. The new machine said what was wrong, got the real history from the others, and paid a baker in private. A chain needs this, or only its founders can use it. Newcomers can't vote yet, joining gets slower as the history grows, and I ran it all on one computer.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin join-demo
```

The program is [src/bin/join-demo.rs](../src/bin/join-demo.rs).

## How it was built

1. **A new machine finds the others from one address** Every machine had a fixed list of the others from the day the network opened, so nobody could come in later. Now one address is enough, and nobody can put somebody else on the list. Test: `a_new_machine_finds_the_others_from_one_address`
2. **A stranger joins with one line** A newcomer needed a file and had to be named in it. Now an address and the network's name are enough. The name is made from the network's own rules, so a machine can't pass off another one. Test: `a_stranger_joins_with_one_line`
3. **A machine says what is wrong with a made-up history** Made-up turns were dropped without a word. Now a machine tells its owner what was wrong and who sent it or signed it, and it asks the others first when it misses something. Test: `a_made_up_history_is_found_out`
4. **A machine can move, and the others notice who is gone** Every machine was tied to the address it had on the first day. Now it can move with one command. The others find it by its key, stop sending to the old address, and say when somebody is gone or back. Test: `a_machine_can_move_to_another_address`
5. **A payment is for one network, and it runs out** Somebody you paid on a test network could have used that payment again in another one, or a lost one could turn up a year later. Now each names its network and lasts twenty minutes at most. Test: `a_payment_is_for_one_network_and_runs_out`
6. **A stranger joins past a liar and pays in private** This puts the whole project in one program: one line to join, a liar at the door who gets nothing, and then a private payment from the stranger's own machine. Test: `a_stranger_gets_past_a_liar_and_pays_in_private`

221 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
