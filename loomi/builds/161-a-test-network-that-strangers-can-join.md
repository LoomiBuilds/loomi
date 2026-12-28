# A test network that strangers can join

This is the way in to a blockchain: how somebody new gets a machine, a wallet and some worthless test money. When I ran it, a stranger joined with one command, got money with another and paid a friend in secret. Then the giver opened every file and still couldn't say who got any, and somebody greedy got 7 gifts instead of 40. A chain needs this, or only the people who started it can use it. All of it ran on one computer so far, a payment hides among only 8 coins, and no expert has checked it.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin testnet-demo
```

The program is [src/bin/testnet-demo.rs](../src/bin/testnet-demo.rs).

## How it was built

1. **Private payments no longer need a file that Windows doesn't have** Private payments read random bytes from a file that Windows doesn't have. Now they ask the system. On the way i found that a locked question could be answered in plain if the other machine moved, and mended that too. Test: `private_payments_work_when_no_file_can_be_opened`
2. **Test money goes to somebody who never says who they are** A limit per person would need a list of people. Here the asker makes the coin and never gives an address, and their computer has to work for it. There is one gift every few turns, whoever asks. Test: `test_money_is_given_to_somebody_who_never_says_who_they_are`
3. **A wish for test money travels quietly through the network** If a wallet asked the giver directly, they would see which computer it came from. Now it asks its own machine, and the wish goes from machine to machine until one of them tells everyone. Test: `a_wish_gets_to_the_tap_and_nobody_knows_who_asked`
4. **A stranger gets test money with one command** Until now, whoever joined had to wait for the person who opened the network to send them money. Now one machine can give it away by itself, and a wallet asks for it without saying whose it is. Test: `a_stranger_asks_for_test_money_with_one_command`
5. **A whole test network opens with one command** Opening a network took a command for every machine, typed in the right order. Now one command makes and runs all four, and writes a page that tells strangers what to do, line by line. Test: `a_whole_test_network_opens_with_one_command`
6. **A network can run on a rented server** Most rented servers are reached at an address that the server itself doesn't have, and there my machines refused to start. Now they do, and they find each other on the same computer too. Test: `a_rented_server_can_run_a_network_at_an_address_it_does_not_have`
7. **The giver opens everything, and can't say who got any** Whoever hands out test money sees more than a stranger. Now they can go through all they kept: they find every gift, and sometimes that one was spent, but never whose it was. Test: `whoever_gives_test_money_knows_which_coins_but_not_whose`
8. **A checker that believes no machine reads all the ledgers** If the machines had a mistake in them, all would be wrong together and nobody would notice. This one counts the money by its own rules, and I broke ledgers on purpose to see it catch them. Test: `a_ledger_that_was_broken_on_purpose_is_always_caught`
9. **People without a script live through crashes and splits** Nobody had seen all parts at once. Now real machines are killed and cut off while made-up people pay. It showed at once that a wallet on a slow line could wait forever, and that is mended. Test: `people_without_a_script_live_through_a_hard_day`
10. **A machine that missed a lot finds its way back** On a bad line, a machine that had been cut off lost its place and could stay behind for good, and its owner couldn't reach their money. Lost wishes for test money are said again now too. Test: `a_machine_that_missed_a_lot_catches_up_on_a_bad_line`
11. **A wallet never goes back to an older ledger** A machine that was cut off could show a wallet an old ledger. The wallet then used a coin a second time, and two payments with one coin can show which coin it was. Test: `a_wallet_never_goes_back_to_an_older_ledger`
12. **People make coins and use programs while machines crash** The long run only had payments. Now people also make coins and keep money in a program. A lost proof showed up, and a wish for test money that ran out is made again. Test: `a_wallet_makes_a_coin_and_keeps_money_in_a_program`
13. **Newcomers join late and get a say while machines crash** In the long run only the first four machines had a say, and all were there from the start. Now machines come in late, people put up money for them, and the checker knows whose stake is needed. Test: `a_newcomer_with_a_stake_is_needed_like_the_first_ones`
14. **One machine lies on a hard day, and the others catch it** In the long run everybody was honest. Now one machine signs its turn twice and pays two people with the same money, while others crash. The rest have to catch it, and nobody else may be blamed. Test: `a_machine_that_lies_once_among_real_ones_is_caught`
15. **The rules change while machines crash, and four faults are mended** A network has to get new rules without stopping, also on a bad day. Trying that for long showed four ways in which machines got stuck for ever. Each has a test now. Test: `the_rules_change_while_machines_stop_and_start`
16. **Two halves of the network no longer wait for each other forever** If a machine voted and went off, only some had heard it. The two sides then counted differently, and nothing was settled again. Now such a vote is passed on until something newer is settled. Test: `nobody_waits_for_somebody_who_waits_for_them`
17. **A machine with a long ledger is back in seconds** One lost turn early in the file made a machine work out the voters from the opening again and again. With 2,500 turns it took 20 seconds to start, and now it takes 3. Test: `a_turn_that_got_lost_doesnt_make_a_machine_slow_to_start`
18. **A payment outlives the machine that looked after it** If the machine that told everyone about a payment was killed, nobody said it again, and it could be lost. Now everyone who heard it says it again after a while, at a random moment that points at nobody. Test: `a_payment_isnt_lost_with_the_machine_that_looked_after_it`
19. **A wallet sends an unfinished payment again before it reads** In a run of 2,400 turns a payment ran out, because the wallet read the whole ledger before it sent it again. Now it goes out first. After that, five new runs were clean. Test: `a_payment_from_the_last_time_goes_out_before_anything_is_read`

288 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
