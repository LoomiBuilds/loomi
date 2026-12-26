# Private payments that five machines can check

This is the payment part of a blockchain, where everyone can normally read who paid whom. I built payments that hide the amount and the people, and ran them on five machines. Dave was paid in secret, and a stranger reading everything found no trace of him. The machines refused a coin spent twice and a changed amount, and all five ended with the same records. A chain needs this so that using it doesn't show your money to everyone. With so few people a stranger can still make a good guess, and no expert has checked it.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin private-demo
```

The program is [src/bin/private-demo.rs](../src/bin/private-demo.rs).

## How it was built

1. **A wallet can pay without showing how much** Hidden payments only worked inside one program. Now a wallet can send and find them on the network. The proof in each one had to get ten times smaller first, or the machines couldn't keep up. Test: `a_wallet_can_pay_without_showing_the_amount`
2. **Hidden money can become public money again** Money could go into hiding but never come back out. Now a wallet can take some out for anyone and keep the rest hidden. And no more can come out than ever went in, even if my proofs turn out to be wrong. Test: `hidden_money_can_become_public_again`
3. **A payment can hide which coin it used** Each private payment named the coin it spent, so anyone could follow the money. Now it only says that it was one of eight. A spent coin leaves a mark that fits nobody, so it still works only once. Test: `nobody_can_tell_which_coin_was_spent`
4. **A wallet hides its coin among seven others** A payment used to name the hidden coin it spent, so anyone could follow the money. Now the wallet shows eight coins it could be. Each machine also checks the slow proofs once, not every time. Test: `a_wallet_never_names_the_coin_it_spends`
5. **See what a stranger can work out, next to what the owner reads** Hiding something is only worth as much as what others can't work out. This tries to narrow down which coin was spent and how much it could be, and says so when a payment gave itself away. Test: `a_stranger_and_an_owner_read_the_same_ledger`
6. **Pay in private on five machines, and see what others can read** The private parts had never been shown together on five machines. That was slow too, so a wallet now checks each proof only once, and making and checking them is quicker. Test: `the_private_payment_demo_runs_from_start_to_finish`

136 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
