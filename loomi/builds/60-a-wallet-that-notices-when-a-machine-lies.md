# A wallet that notices when a machine lies

This is the part of a blockchain that people touch: a wallet to pay with, and an explorer to look things up. I ran five machines that keep one shared record, and one of them lied. It said Alice had 980 when she had 80, and her wallet noticed. People paid each other, made tickets and filled a fund that paid Carol by itself. A chain needs this because nobody should have to trust a single machine. The key files aren't locked, everyone can see every payment, and reading it all gets slower as the record grows.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin wallet-demo
```

The program is [src/bin/wallet-demo.rs](../src/bin/wallet-demo.rs).

## How it was built

1. **A wallet can prove its payment went through** A person had no way to use the network from outside. Now a wallet can send a payment and get proof that most machines voted for it, so it doesn't have to believe the one it asks. Test: `a_wallet_gets_proof_that_its_payment_was_written_down`
2. **A wallet can check what someone really has** A machine could have told a wallet any balance it liked. Now the votes cover all balances, so one machine can prove what somebody has, and a wallet refuses answers older than what it has already seen. Test: `a_wallet_knows_a_balance_without_trusting_one_machine`
3. **Anyone can read the newest turns and check them** Looking something up meant having your own copy of the ledger. Now anyone can ask the machines for the newest turns, and see for themselves if a machine left something out. Test: `a_stranger_can_read_the_newest_turns_without_a_copy`
4. **The explorer can look up a person** You could read the turns, but not ask what happened to one person. Now you can, and it also finds money that came from a program or a sale that somebody else set off. Test: `a_person_can_be_looked_up_in_the_whole_history`
5. **A wallet can use coins and programs, and check the result** Wallets could only send plain money. Now they can make and send a coin and use a program. The machines vote on those amounts too, so one that lies about them isn't believed. Test: `a_wallet_can_use_coins_and_programs_and_check_them`
6. **A wallet is still there when you open it again** A wallet's key was gone as soon as the program stopped, and the money with it. Now it stays in a file that only its owner can read, and a damaged file gives an error instead of a new, empty wallet. Test: `a_wallet_is_still_there_when_it_is_opened_again`
7. **You can pay someone the same amount twice** A second payment of the same amount to the same person was lost, and the wallet showed the first one's proof for it. Now every payment is its own, and sending one again still counts once. Test: `the_same_payment_can_be_made_twice`
8. **A wallet can say which machine lied** A wallet ignored a lie without telling anyone. Now it counts them for each machine, and it knows the difference between a machine that lies and one that is only slow. Test: `a_wallet_can_say_which_machine_lied`
9. **Wallets, a lying machine and an explorer, in one program** All the pieces worked in tests, but nobody could watch them work together. Now one program shows people using their wallets while a machine lies to them, and then looks up what happened. Test: `the_wallet_demo_runs_from_start_to_finish`

133 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
