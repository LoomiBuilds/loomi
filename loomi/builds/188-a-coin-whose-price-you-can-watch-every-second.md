# A coin whose price you can watch every second

This is the market of a blockchain, the part where people buy and sell a coin somebody made. I built one where the price can move in every turn, about once a second. When I ran it, early buyers got more for their money than late ones. A cheating machine made 281 threads from Ben, who took any price, and 18 from Ann, whose wallet set a limit. A chain needs this so everyone can check how a price came about. It can't stop programs from being first or prove that a machine cheated, everybody sees each order, and it all ran on one computer.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin price-demo
```

The program is [src/bin/price-demo.rs](../src/bin/price-demo.rs).

## How it was built

1. **A new coin can change its price in every turn, from the first one** One price for two minutes meant that coming early gained nothing. Now whoever buys before others pays less, and running networks go over without losing an order. Test: `a_new_coin_can_change_its_price_in_every_turn_from_the_first_one`
2. **The wallet picks a limit that leaves a cheating machine little** A machine can buy one turn before you and sell after you. Now the wallet says what that could earn it, sets your limit by that, and lets you choose another one. Test: `a_cheating_machine_earns_little_from_an_order_with_a_close_limit`
3. **Watch a price move every second, and a cheat try its luck** You can now see a new coin's price move as ten robots, Ann and Ben trade. A cheating machine made 281 threads from an order without a limit, and 18 from one with the wallet's limit. Test: `a_price_moves_from_the_first_turn_and_a_cheat_gains_little_from_a_careful_order`
4. **Draw how a price moved, with every trade counted** A website could only see the newest price. Now anyone can get candles, every price since a turn, and when all of a coin first cost 10,000 or 25,000, without learning who traded. Test: `the_candles_of_a_coin_add_up_trade_by_trade`
5. **Anyone can draw how a price moved, right in the terminal** Nobody writes a price down in the ledger. Now somebody who wasn't there, and has no wallet, can work out every price from the orders and see it drawn. Test: `a_drawing_of_a_price_shows_every_high_and_low`

334 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
