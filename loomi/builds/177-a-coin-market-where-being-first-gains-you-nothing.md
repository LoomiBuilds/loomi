# A coin market where being first gains you nothing

A blockchain is a list that many computers keep together, and people can make their own coins on it. I built a market where anybody can buy and sell such a coin. When I ran it, ten robots and a cheating machine rushed in first, and Ann came last. All of them got 37699 coins for 400 threads. A chain needs this because being first often beats everybody else. It can't make a coin worth anything: when nearly everybody sold at once, each robot got 149 back. Orders can be seen by all, only not whose they are, and it all ran on one computer.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin market-demo
```

The program is [src/bin/market-demo.rs](../src/bin/market-demo.rs).

## How it was built

1. **A pool works out one fair price for everybody** A market needs a price without waiting for a seller. Here all trades of a round get the same one, in any order, and thousands of small trades couldn't take out more than they put in. Test: `many_small_trades_never_take_out_more_than_they_put_in`
2. **A new coin opens with its own market, at one price for all** Whoever is fastest usually gets a new coin cheapest. Here everybody who buys in the first two minutes pays one price, and the maker starts with nothing. Test: `whoever_comes_last_in_the_opening_pays_what_the_first_one_pays`
3. **Makers earn from trades, and their picture never changes** A maker gets no free coins to throw at the others. They get a small part of each trade, and the picture is in the ledger, so looking at a coin asks no stranger's computer. Test: `a_maker_earns_from_trades_and_shows_a_picture_that_never_changes`
4. **Selling first after the opening no longer takes others' money** I let a machine cheat, and it won even against a careful buyer. My price was too low, so the first to sell took money from the rest. Now a round has the price that the pool has afterwards. Test: `a_machine_that_cuts_in_line_gains_nothing_from_whoever_is_careful`
5. **A running network gets markets, for all in the same turn** Until now markets only worked in networks opened to try them. A network that runs already can go over to them without splitting, and a machine that nobody updated stops and says why. Test: `a_running_network_goes_over_to_markets_in_the_same_turn`
6. **The wallet opens a market, and nobody sees who buys** A market nobody can reach is no use. Now one command makes a coin and opens its market, the wallet says what an order would get before you send it, and the ledger never shows whose key is trading. Test: `a_wallet_opens_a_market_and_nobody_sees_who_buys`
7. **Anyone can see how a price came about, without a wallet** The ledger has the orders at a market, but not what came out. Now the explorer works out every round again and shows its price, the picture, and what is really in the market. Test: `the_explorer_shows_how_a_price_came_about`
8. **People trade while machines crash, and a late order lets go** An order that came too late for its round kept the wallet busy for up to two minutes, though it could never happen. I mended that and let people trade for 51 minutes while machines crashed and one lied. Test: `an_order_that_came_too_late_does_not_hold_up_the_wallet`
9. **Robots and a cheat rush in, and Ann pays the same** Mostly whoever is first gets a new coin for the lowest price. This shows a real machine cutting in line in front of ten robots, and gaining nothing over Ann, who comes last. Test: `robots_and_a_machine_that_cuts_in_line_pay_the_same_as_ann`

312 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
