# A network that changes its rules without splitting

A blockchain is many machines that keep the same list of payments, so they all have to follow the same rules. I built a way to change those rules while the machines run. In my demo four machines switched in the same turn, and after that nobody could pay in the old way that showed which coin was used. A machine and a wallet that were never updated stopped, said why, and went on with the new version. It all ran on one computer, a payment hides among only 8 coins, and what was paid in the old way can still be followed.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin rules-demo
```

The program is [src/bin/rules-demo.rs](../src/bin/rules-demo.rs).

## How it was built

1. **All machines come to the same turn for new rules** If some machines follow a new rule today and others tomorrow, there are two histories. Now each says in the ledger which rules it knows, and when enough are ready, all work out the same turn for the change. Test: `everyone_comes_to_the_same_turn_for_new_rules`
2. **A machine that doesn't know the new rules stops and says why** If it went on, it could end up with a history that nobody else has. Now it warns its owner early, stops before the first such turn, and goes on from its own folder with the new version. Test: `a_machine_with_old_rules_stops_in_time_and_goes_on_later`
3. **The first new rule: no payment shows which coin it used** The first ways to pay in secret let anyone follow a coin from payment to payment. From a turn that all machines agree on, those are refused, and money from before can still be spent. Test: `after_the_change_no_payment_shows_which_coin_it_used`
4. **Four machines change their rules, and a coin's trail ends** A stranger can follow a hidden coin from hand to hand until the rules change. After that the trail ends. It also showed me that wallets stamped some payments one period too early, and that is fixed. Test: `a_stranger_can_follow_a_coin_until_it_hides`
5. **A new network starts with the newest rules** A new network began with the first rules, so for 70 minutes people could still pay in the way that shows which coin they used. Without stakes in the ledger, that never ended. Test: `a_new_network_opens_with_the_newest_rules`
6. **A wallet with old rules says so and doesn't pay** An old wallet went on paying after its network had changed the rules. Now it warns its owner before the change, and from that turn on it sends nothing and says what to do. Test: `a_wallet_with_old_rules_says_so_and_does_not_pay`

255 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
