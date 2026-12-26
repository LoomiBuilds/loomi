# A payment network that survives a very bad day

This is the part of a blockchain where machines that don't trust each other keep one list of payments. I let a thief promise the same 900 to Bob and Carol while messages got lost, one machine stopped and strangers sent junk. Only one of the two got proof of the money, all six honest machines could prove who lied, and every balance added up. A chain needs this because machines fail and people cheat. It ran on one computer with one liar in seven, a third of them lying together could break it, and these payments are open for all to read.

## Run it

With Rust installed, from the `loomi` folder:

```
cargo run --bin bad-day-demo
```

The program is [src/bin/bad-day-demo.rs](../src/bin/bad-day-demo.rs).

## How it was built

1. **A machine that tells two stories is caught** A machine whose turn it is could tell some that Bob got the money, and others that Carol did. Nobody noticed that they had heard different stories. Now both versions, signed by the liar, are proof that anyone can check. Test: `a_machine_that_tells_two_stories_is_caught`
2. **One stranger's junk no longer pushes out everyone else** One stranger could fill a machine's whole inbox, and payments that came after that were lost. Now senders take turns, and whoever takes up the most room loses their newest message. Test: `a_flood_of_junk_does_not_stop_anyone_else`
3. **Payments that can't be paid no longer block the ones that can** Someone with no money could sign thousands of payments and fill the line until real ones were turned away. Now a place in a full line depends on what the payer really has. Test: `payments_that_cannot_be_paid_do_not_take_up_the_line`
4. **A machine that stops halfway still keeps its promises** A machine that forgot its own votes and turns could sign a second story and look just like a thief. Now it writes each one down before it says it, and keeps to that when it starts again. Test: `a_machine_that_stops_halfway_keeps_its_promises`
5. **A thief can't cut one machine off from the rest** A thief could send one honest machine broken pieces, or four spare versions of its turn. After that, the real turn was refused and that machine never found its way back to the others. Test: `a_thief_cannot_cut_one_machine_off`
6. **A thief can't keep two halves apart with its votes** A thief could tell each half of the network that it was on their side. Nobody compared the votes, so it wasn't caught, and the halves could go on without each other. Test: `a_thief_cannot_keep_two_halves_apart_with_its_votes`
7. **A payment with proof can no longer be undone** I played hundreds of bad days with dice. On one, every machine called a payment settled and then went back on it. Now machines vote and then pledge, and only pledges count as proof. Test: `a_payment_with_proof_cannot_be_undone`
8. **Seven machines come through a terrible day** I wanted to see all the trouble at once. Early runs got stuck: machines never compared what a thief told them, and one that was off never heard who lied. Both are fixed. Test: `seven_machines_survive_a_very_bad_day`

191 tests pass. This is a prototype that no expert has reviewed, and it is not for real money.
