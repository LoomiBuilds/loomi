# A shop where customers vote on the earnings

A blockchain can hold small programs that decide when money may move, and every machine checks them. I built a shop out of two of those, one for orders and one for votes. When I ran it on five machines, a buyer whose honey never came got his money back, the keeper couldn't take the earnings, and the members voted to pay a baker. A chain needs this so that people can agree on rules without one person holding all the money. It can't see a parcel, so a buyer could lie about it, and it only knows the time because one account tells it.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin shop-demo
```

The program is [src/bin/shop-demo.rs](../src/bin/shop-demo.rs).

## How it was built

1. **A program can remember something about everyone** A program could only remember eight values. A shop has to know who bought what, and a vote has to know who already voted. Test: `a_program_can_remember_something_about_everyone`
2. **A busy server gets time to answer before a payment is given up** When the server was slow, the client took its silence for a no and gave up on good payments. Now only a real no counts, and it waits longer after each silence. Test: `a_busy_server_is_given_time_to_answer`
3. **A wallet can read what a program remembers, with proof** A shopper should be able to see their order in the shop's program without a copy of the ledger, and without trusting the machine that answers. Test: `a_wallet_can_read_what_a_program_remembers`
4. **A program can hold and pay out coins that people made** A share in the shop should be a real coin that its owner can keep, send or sell. For that, a program has to be able to take such coins in and pay them out. Test: `a_program_can_hold_and_pay_out_coins_that_people_made`
5. **A program can call another one, and all of it happens or none** The shop's money should only move when the members' vote says so. For that, the program that counts the votes has to be able to tell the shop what to do. Test: `a_program_can_call_another_one`
6. **A long program can be published in parts** A program had to fit in one message, which is about 80 short steps. A shop with stock, orders and refunds needs more than that. Test: `a_long_program_can_be_published_in_parts`
7. **A shop holds your money until the goods arrive** You pay a shop before you see what you bought. Here the money is set aside, and if nothing arrives in time you can take it back. Test: `a_shop_keeps_the_money_aside_until_the_goods_arrive`
8. **Members vote on what the shop does with its earnings** A shop only belongs to its customers if they decide about its money. A payment goes out once more than half of all shares have said yes. Test: `the_members_of_a_shop_decide_what_happens_to_the_earnings`
9. **The explorer tells orders and votes in plain words** The ledger only has numbers like 2, 1 for an order. Now anyone can read who ordered what and how a vote went, but only if the program really follows the shop's rules. Test: `the_explorer_tells_orders_and_votes_in_plain_words`
10. **A shop on five machines that you can run and watch** The rules for the shop and the vote only ran in tests until now. This puts them on five machines, with wallets, a late order and a real decision about money. Test: `the_shop_demo_runs_from_start_to_finish`

163 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
