# A ledger that survives every machine being killed

This is the memory of a blockchain: the files where each machine keeps the history of who paid whom. I built it so that five machines can all be killed while people are paying, and start again from their files. When I ran it, every settled payment was still there, the hidden ones too, and the total was still 1000. Then I changed one byte in one file, and that machine said where the damage was and got the missing part from the others. A chain needs this because computers stop without warning. It all ran on one computer, and I haven't tried a real power failure.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin memory-demo
```

The program is [src/bin/memory-demo.rs](../src/bin/memory-demo.rs).

## How it was built

1. **A machine keeps its ledger on disk and starts again from it** When every machine was switched off at once, nobody was left to ask for the history, and all of it was gone. Now each one has it in a file, checks all of it again and goes on. Test: `a_ledger_is_still_there_when_everyone_was_switched_off`
2. **What was settled is still settled after everyone was off** The turns on disk say what happened, but not that nobody can undo it. Now the votes that settled it are kept too, so one machine alone can prove a payment again. Proof against a liar stays as well. Test: `what_was_settled_stays_settled_after_a_restart`
3. **A damaged ledger says where it hurts and is made whole again** One broken byte made a machine refuse its whole ledger. Now it can keep every good turn, get the missing ones from another machine and go on. The damaged file is never deleted. Test: `a_damaged_ledger_is_made_whole_again`
4. **A machine knows how long it waits for the disk** Remembering has a price, and nobody knew it. A machine now counts it: five waits a turn. The one that writes used to wait seven times, because it made two promises where one is enough. Test: `a_machine_waits_for_the_disk_no_more_than_it_has_to`
5. **Anyone can check a saved ledger without running a machine** Only a machine could tell whether its ledger was fine. Now a small tool does every check again, says in plain words what is damaged or missing, and changes nothing. Test: `anyone_can_check_a_saved_ledger`
6. **A wallet's file can be locked with a password** Whoever found a wallet's file could spend the money in it. With a password they have to guess it first, each guess costs time and memory, and the file doesn't even say whose wallet it is. Test: `a_wallet_can_be_locked_with_a_password`
7. **Five machines are killed and come back with everything** The files only matter if they hold up when a machine really dies. So each one is its own process here, and gets killed while people pay. Test: `a_network_comes_back_after_all_of_it_was_killed`

202 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
