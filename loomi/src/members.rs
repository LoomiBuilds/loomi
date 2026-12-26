//! The `members` module is a program written in plain words, like `shop`. People who own shares
//! vote in it on what a shop does with its earnings. A share is a coin that somebody made, see
//! `user_coin`, so it can be sent and sold like any other.
//!
//! A proposal is to pay somebody. It goes through as soon as more than half of all shares say
//! yes, and the vote that decides it also makes the shop pay. There is no "no", because saying
//! nothing has the same effect. Shares that were lost count as saying nothing too, so if half
//! of them are gone, nothing can be decided any more.
//!
//! To vote, people put their shares into the program. They stay there until every vote they were
//! used in is over. Otherwise the same shares could vote again for their next owner. Many votes
//! on Ethereum lock tokens for this reason, and others count what everyone had at one moment.

use program::{Op, Value};
use program_book::ProgramId;
use program_text::{parse_long, read_form};
use shop::SPEND;
use signature::{PublicKey, Signature};
use user_coin::CoinId;

/// What the first input says to do.
pub(crate) const PROPOSE: i64 = 1;
pub(crate) const YES: i64 = 2;
pub(crate) const LEAVE: i64 = 3;

/// The vote on the earnings of `shop`. There have to be exactly `supply` of the coin `share`,
/// and nothing here can check that, so whoever joins should. A vote is over after `period`
/// seconds on the ledger's clock.
///
/// The shop has to be told that it belongs to this program, with `shop::belong_to`.
pub fn text(shop: &ProgramId, share: &CoinId, supply: i64, period: i64) -> String {
    let hex = |bytes: &[u8]| -> String { bytes.iter().map(|b| format!("{:02x}", b)).collect() };
    format!(
        "
        paid  0  equal  require
        coin  0  equal  jump-if talk

        # shares came in. note how many this person has here
        coin  {share}  equal  require
        20  caller  20  caller  recall  coins-paid  add  remember
        jump done

        talk:
        0  20  caller  recall  less  require         # only for people with shares in here
        input 0  {LEAVE}  equal  jump-if leave
        input 0  {YES}  equal  jump-if yes
        input 0  {PROPOSE}  equal  require

        # propose: a person and an amount
        0  now  less  require                        # without a clock it would never end
        load 0  1  add  store 0
        10  load 0  input 1  remember
        11  load 0  input 2  remember
        12  load 0  now  {period}  add  remember
        22  caller  load 0  remember
        jump done

        # yes: a proposal that isn't over or decided. count the shares that are new in this vote
        yes:
        now  12  input 1  recall  less  require
        20  caller  recall  1000  input 1  add  caller  recall  subtract  store 1
        0  load 1  less  require
        1000  input 1  add  caller  20  caller  recall  remember
        13  input 1  13  input 1  recall  load 1  add  remember

        # these shares stay until the last of their votes is over
        12  input 1  recall  21  caller  recall  less  jump-if locked
        21  caller  12  input 1  recall  remember
        locked:

        # is it more than half?
        {supply}  13  input 1  recall  13  input 1  recall  add  less  0  equal  jump-if done
        {shop}  0  {SPEND}  10  input 1  recall  11  input 1  recall  call 3
        10  input 1  0  remember
        11  input 1  0  remember
        12  input 1  0  remember
        13  input 1  0  remember
        jump done

        # leave: take all shares out again
        leave:
        now  21  caller  recall  less  0  equal  require
        caller  {share}  20  caller  recall  pay-coins
        20  caller  0  remember
        done:
        ",
        shop = hex(shop),
        share = hex(share),
        supply = supply,
        period = period,
        PROPOSE = PROPOSE,
        YES = YES,
        LEAVE = LEAVE,
        SPEND = SPEND
    )
}

/// What is different from one vote to the next.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Rules {
    pub shop: ProgramId,
    pub share: CoinId,
    pub supply: i64,
    pub period: i64,
}

/// The rules of a vote. None if any step is not the way `text` has it.
pub fn rules_of(code: &[Op]) -> Option<Rules> {
    // These four are nowhere else in the text.
    let shop = Signature::clone_from_slice(&[1; 64]);
    let share = Signature::clone_from_slice(&[2; 64]);
    let (supply, period) = (i64::min_value(), i64::max_value());
    let form = parse_long(&text(&shop, &share, supply, period)).expect("the text is a program");
    let blanks =
        [Value::Coin(shop), Value::Coin(share), Value::Number(supply), Value::Number(period)];
    let found = read_form(code, &form, &blanks)?;
    match (found[0], found[1], found[2], found[3]) {
        (Value::Coin(shop), Value::Coin(share), Value::Number(supply), Value::Number(period)) => {
            Some(Rules { shop, share, supply, period })
        }
        _ => None,
    }
}

/// What a member says to propose that the shop pays somebody.
pub fn propose(to: PublicKey, tokens: i64) -> Vec<Value> {
    vec![Value::Number(PROPOSE), Value::Person(to), Value::Number(tokens)]
}

/// What a member says to agree to a proposal, with all the shares they have in the program. If
/// this decides it and the shop hasn't earned enough yet, it is refused, and can be said later.
pub fn yes(proposal: i64) -> Vec<Value> {
    vec![Value::Number(YES), Value::Number(proposal)]
}

/// What a member says to get their shares back. To put shares in, just give them to the program.
pub fn leave() -> Vec<Value> {
    vec![Value::Number(LEAVE)]
}

/// Where the program keeps how many shares said yes. It is zero once that was enough.
pub fn yes_for(proposal: i64) -> (Value, Value) {
    (Value::Number(13), Value::Number(proposal))
}

/// Where it keeps how many shares somebody has in it.
pub fn shares_of(member: PublicKey) -> (Value, Value) {
    (Value::Number(20), Value::Person(member))
}

/// Where it keeps how many of somebody's shares were already counted for a proposal.
pub fn counted_for(proposal: i64, member: PublicKey) -> (Value, Value) {
    (Value::Number(1000_i64.wrapping_add(proposal)), Value::Person(member))
}

/// Where it keeps the number of the last thing that somebody proposed.
pub fn newest_proposal_of(member: PublicKey) -> (Value, Value) {
    (Value::Number(22), Value::Person(member))
}
