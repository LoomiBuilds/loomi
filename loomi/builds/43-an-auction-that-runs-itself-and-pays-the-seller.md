# An auction that runs itself and pays the seller

I built an auction that runs itself. Outbid people get their money back and the seller is paid at the end. I wanted to see plain written rules handle money.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin auction-demo
```

The program is [src/bin/auction-demo.rs](../src/bin/auction-demo.rs).

## How it was built

1. **A small program can decide where money goes** Every new kind of payment needed a change to the server. Now rules like an auction's can be written as a short program, and one that never ends is stopped. Test: `a_small_program_can_run_an_auction`
2. **Anyone can publish a program to the ledger** A program could run, but it had nowhere to live. Now someone signs it, it goes into the ledger with its own address, and nobody can change its steps after that. Test: `anyone_can_publish_a_program_to_the_ledger`
3. **A program in the ledger can hold money and pay it out** Programs had an address, but nobody could use them. Now a signed payment can call one. If the program fails halfway, the money and its memory stay as they were. Test: `a_failed_call_changes_nothing`
4. **A program can be written in plain words** Until now you had to write a program in Rust. Now you can type words like paid, less and pay, and a mistake tells you which line it's on. Test: `a_program_can_be_written_in_plain_words`
5. **The explorer shows what a program did with the money** The ledger says who called a program, but not what the program did. The explorer now runs each call again and shows who got paid and what is left. Test: `the_explorer_shows_what_a_program_did`
6. **An auction can end on time and pay the seller** The auction could take bids but never end. Programs can now read the ledger's clock, so once the time is up anyone can close it and the seller gets paid. Test: `an_auction_pays_the_seller_when_the_time_is_up`
7. **A whole auction you can run and watch** All the parts worked on their own, but nobody could watch them work together. Now one program runs an auction from the first bid until the seller is paid, and stops broken programs on the way. Test: `the_auction_demo_runs_from_start_to_finish`

106 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
