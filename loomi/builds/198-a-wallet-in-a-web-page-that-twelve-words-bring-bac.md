# A wallet in a web page that twelve words bring back

A wallet is how people use a blockchain: it holds their keys and signs what they do. I built one that is just a web page, so there is nothing to install. When I ran it, a real browser got test money, bought a coin, sold some and paid a friend in secret. Then the browser was closed, and in a new one twelve words brought back everything, even a payment that came in between. A chain needs a way in like this. The page can't stay unlocked when you close it yet, and you have to trust whoever sends it.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin page-demo
```

The program is [src/bin/page-demo.rs](../src/bin/page-demo.rs).

## How it was built

1. **A machine can open a small door for websites, and it keeps no list** A browser can't talk to my machines. Now it can ask one about coins and prices and hand in what somebody signed, and nothing about the visitor is written down. Test: `a_website_can_ask_a_machine_and_it_remembers_nobody`
2. **A million threads are 1 LOOM, so prices move in fine steps** With whole threads only, a cheap coin had hardly any prices to choose from. I also mended the ledger check, which could call a good ledger broken while its machine was still writing. Test: `one_loom_is_a_million_threads`
3. **A wallet in plain JavaScript that pays in private** A page can only keep your secret if it does the arithmetic itself. This one makes the same keys as the rust wallet, finds your hidden coins and signs private payments that a machine's books accept. Test: `a_wallet_in_javascript_pays_in_private_and_the_machines_agree`
4. **A wallet in a page catches a machine that lies to it** A page can only ask one machine. Now it checks every answer against the votes of the others, and it finds its own money without saying which is its own. Test: `a_wallet_in_a_page_reads_everything_and_catches_a_machine_that_lies`
5. **A wallet in a page follows who votes, and knows the price itself** Machines join and leave, and a page that only knew the first ones would soon believe nobody. Now it works out from the ledger who votes and what a payment costs. Test: `a_wallet_in_a_page_follows_the_voters_as_they_change`
6. **Twelve words bring a whole wallet back** A page can be closed or a computer lost at any time. Whoever wrote down twelve words gets the hidden money, the open money and every coin back, on any computer. Test: `a_wallet_in_a_page_comes_back_with_twelve_words`
7. **A web page gets test money without saying who asks** Somebody with nothing but a page needs their first money. Now it asks through the door, and the private payments that the door wrongly refused before get through too. Test: `a_wallet_in_a_page_gets_test_money_and_pays_with_it`
8. **A wallet in a page buys a coin, sells it and works out the price** Whoever buys from a web page shouldn't have to believe a machine about a price. The page now works it out itself and says before you sign what you would get. Test: `somebody_with_a_page_buys_a_coin_sells_it_again_and_sends_some`
9. **A page with buttons: get test money, buy, sell, send, start over** The wallet could do all of it, but only for programs. Now anyone can open a page and press buttons, and twelve words bring everything back in another browser. Test: `a_person_opens_a_page_and_has_a_wallet`
10. **Tom loses his browser, and twelve words bring back his wallet** One command now opens a test network with the wallet page. The demo shows what that is good for: someone pays Tom while his wallet is gone, and his words find that money too. Test: `one_command_opens_a_network_and_a_page_with_a_wallet`

351 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
