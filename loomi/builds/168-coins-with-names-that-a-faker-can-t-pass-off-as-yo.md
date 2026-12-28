# Coins with names that a faker can't pass off as yours

This is the part of a blockchain where people make coins of their own, and I gave those a name, a short ticker and a number that nobody can choose. When I ran it, mia made a coin and sent some to ben, and then rex made one with exactly the same words. Ben's wallet showed both with their number and maker, and refused to send until he said which one. A chain needs this because anyone can copy a name. It can't know who is honest, so somebody has to tell you the right number, and everyone can see who has these coins.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin coin-demo
```

The program is [src/bin/coin-demo.rs](../src/bin/coin-demo.rs).

## How it was built

1. **The network's own money is called threads** The wallet only said numbers, so 100 could be anything. Now it says 100 threads. A coin that somebody makes needs a name of its own next, and nobody should mix up the two. Test: `the_networks_own_money_is_called_threads`
2. **A coin can have a name, a ticker and a number** Until now a coin was only a long row of letters. A name is easier to remember, but anyone can copy one. So each coin also gets a number in the order they were made, and nobody can pick theirs. Test: `a_coin_has_a_name_that_never_changes`
3. **A running network goes over to coins with names** An old program can't read a coin with a name. If one machine took it and another didn't, there would be two histories. So all of them start with names in the same turn, and older coins keep working. Test: `a_running_network_goes_over_to_coins_with_names`
4. **The wallet sends a coin by its ticker, and won't guess** Nobody can type an id with over a hundred letters. BOAT is easy, but somebody can copy it. So if two coins are called BOAT, the wallet sends nothing, shows who made each, and asks which one. Test: `a_wallet_sends_a_coin_by_its_ticker_and_stops_when_two_have_it`
5. **The explorer looks up a coin, and prints it for a website** Until now nobody could look up who made a coin without a wallet. One command shows it and prints it for a website. I also mended a machine that stopped asking for history it had missed. Test: `the_explorer_shows_a_coin_and_prints_it_for_a_website`
6. **The page for strangers says how to make a coin and send it** Whoever joined the test network never learned that they can make a coin. Also, two machines that joined on one computer at once could pick the same port, and one gave up. Now it picks again. Test: `a_stranger_makes_a_coin_with_the_lines_on_the_page`
7. **A faker copies a coin, and the wallet shows which is which** The parts each worked in a test of their own. Now you can watch people use all of them on one network, with somebody who tries to cheat. Test: `a_faker_copies_a_coin_and_the_wallet_tells_which_is_which`

296 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
