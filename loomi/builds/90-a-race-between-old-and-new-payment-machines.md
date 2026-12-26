# A race between old and new payment machines

In a blockchain, many machines check every payment, so how fast they check decides how many people can pay at once. I built a race: the same payments go through five machines working the old way, then five working the new way. In a fast build, open payments went from about 3,700 a second to 5,500, and private ones from about 100 to 175. All ten machines ended with the same balances. A chain needs this so it doesn't clog up when it's busy. It all ran on one computer, some of the old slowness can't be switched back on, and private payments are still far slower than open ones.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin speed-demo
```

The program is [src/bin/speed-demo.rs](../src/bin/speed-demo.rs).

## How it was built

1. **A machine knows what takes it the most time** I want to make the network faster, and guessing what slows it down is a bad start. Now each machine times its own work, and it keeps those times to itself. Test: `a_machine_knows_what_takes_it_the_most_time`
2. **A machine checks many payments at once** Checking took the most time, and it went one payment after another. Now a machine spreads a pile of them over all its processor cores, and gives the same answers. Test: `many_payments_are_checked_at_once`
3. **Payments travel in groups** Every payment had its own packet, so machines still got them one by one. Now several share a packet, and whoever gets it checks them together. Test: `payments_travel_in_groups`
4. **Who signed a private payment is checked once** A machine looked at the signature again each time a private payment came by or balances were reworked. Now it remembers the good ones, and a changed payment still gets caught. Test: `who_signed_a_private_payment_is_checked_once`
5. **All pieces of a turn share one signature** Putting a turn of 100 payments back together was a machine's slowest work: about 510 ms in my test, because every piece was signed separately. With one signature for all of them it took about 35. Test: `all_pieces_of_a_turn_share_one_signature`
6. **A long ledger no longer slows a machine down** Each turn, a machine copied and hashed everything that ever happened. In my test a turn went from 115 ms to 215 after 4,000 payments. Now it only looks at what is new, and stays at about 106. Test: `a_long_ledger_does_not_slow_a_machine_down`
7. **A payment is found in a long line at once** When many people pay at once, payments wait in line, and a machine kept walking past all of them. With 10,000 waiting, putting 300 in and taking 300 out took about 350 ms in my test. Now it takes 3. Test: `a_payment_is_found_in_a_long_line_at_once`
8. **Half again as many payments fit in a turn** However fast the machines are, a full turn makes everyone else wait. Payments now travel in a shorter form, 141 bytes instead of 216, so 406 fit in a turn where 265 did. Private ones don't get shorter. Test: `more_payments_fit_into_one_turn`
9. **Only balances that changed are worked out again** Every vote covers what everyone has. A machine made that whole tree again each turn, 194 ms for 10,000 people in my test. Now it only touches the 800 or so balances that moved, and that takes 34. Test: `only_balances_that_changed_are_worked_out_again`
10. **A busy machine no longer loses its mail** I flooded five machines, and many payments never arrived: a busy machine didn't empty its mailbox. In my test it kept 746 of 2,000. Now a second thread takes in the mail, all 2,000 arrive, and votes go first. Test: `a_busy_machine_does_not_lose_its_mail`
11. **A payment that got lost is said again** If a payment got lost on the way, only the machine it was handed to knew of it, and others wrote turns without it. Now that machine notices and says it again. In my floods this made hardly any difference to the speed. Test: `a_payment_that_got_lost_is_said_again`
12. **A machine can still work the old way, to compare** To show what got faster, old and new have to run side by side. A machine can now go back to most of its old ways. In my test it agreed with a new one on everything, and was busy for 7.1 seconds instead of 2.1. Test: `the_old_way_and_the_new_way_give_the_same_answers`
13. **Old and new race each other under the same flood** Now anyone can see the difference: the same payments go through five machines the old way and five the new way. In a fast build that's about 3,600 a second against 5,600, and for private ones 100 against 130. Test: `the_speed_demo_runs_from_start_to_finish`
14. **Many hidden amounts are checked in one sum** Private payments were the slow part, because every hidden amount has a proof that was checked alone. Now many go into one sum, and nobody sees more. Private payments went from about 130 a second to 160 to 190. Test: `many_hidden_amounts_are_checked_in_one_sum`

179 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
