# A blockchain where flooding and lying cost you

This is the part of a blockchain that gives people a reason to behave. I made every payment cost a little, and every machine put up a deposit. When I ran it, one person spent nearly 150,000 on junk before she ran out, and a private payment in the middle cost the same 40 as before. Then her machine signed two versions of one turn, lost its whole deposit, and the machine that showed the proof got 31. A chain needs this because strangers will run it. A flood still makes others wait and pay a bit more, and it all ran on one computer.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin honest-demo
```

The program is [src/bin/honest-demo.rs](../src/bin/honest-demo.rs).

## How it was built

1. **Everything costs a little, and hidden money can pay it** Without a price, one person with a small script could fill every turn for free, and a stranger's payment would never get in. Everyone pays the same, so the fee says nothing new about who paid. Test: `everything_costs_a_little_and_a_flood_runs_out_of_money`
2. **A flood makes everything cost a little more until it is over** A flood paid the same small price however long it lasted. Now the price rises while turns are full and falls when they are empty, and everyone who pays in the same period pays the same. Test: `a_flood_makes_everything_cost_a_little_more_until_it_is_over`
3. **A program that works longer costs more** Calling a program cost the same whether it ran for 10 steps or 1,000. Now long runs and notes that every machine has to keep cost more, and a caller who can't pay for it leaves no trace. Test: `a_program_that_works_longer_costs_more`
4. **Machines put up money, and earn some for being there** Nobody loses anything by lying if there is nothing to lose. Now a machine's stake is money in the ledger. It earns new tokens for each period it is there, and can't leave at once. Test: `machines_put_up_money_and_earn_some_for_being_there`
5. **Newcomers get to vote, and those who left stop** The voters were the same ones forever. Now they change with the stakes in the ledger, but only after more than two thirds of the old voters confirm it, so half a network can't make itself enough. Test: `newcomers_vote_and_those_who_left_do_not`
6. **A wallet follows the voters as they change** A wallet only believed the machines that opened the network, so it was lost once they had left. Now it follows each change of voters and checks that the ones before confirmed it. Test: `a_wallet_follows_the_voters_as_they_change`
7. **A machine that tells two stories loses its stake** Lying cost a machine nothing so far. Now its own two signatures prove the lie, half its stake goes at once, it stops voting, and whoever showed the proof gets a small reward. Test: `a_machine_that_tells_two_stories_loses_its_stake`
8. **A machine that stays off loses a little of its stake** The others count on a machine that has a say. Staying away now slowly costs it money and its say, but a restart costs no stake, and nobody loses any while half the network can't be heard. Test: `a_machine_that_stays_off_loses_a_little`
9. **Give your machine a say, paid for with hidden money** Networks opened from the command line ignored stakes, so a newcomer could never vote. Now a wallet puts up money for its machine, and the ledger doesn't say whose machine it is. Test: `a_machine_gets_a_say_and_nobody_sees_whose_it_is`
10. **Flood a network until the money is gone, then catch a liar** All the parts worked alone. This runs them together: a flood that burns 150,000 while a private payment still costs 40, and a machine that signs two stories, loses its stake and is out. Test: `a_flood_ends_when_the_money_does_and_a_liar_has_to_leave`

234 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
