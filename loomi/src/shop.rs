//! The `shop` module is a program written in plain words, like `auction`. Nothing in the
//! accountant knows about shops. All the rules are in the text below, and the functions after
//! it only name the numbers that the program uses.
//!
//! Money for an order is set aside until the goods arrive, which is called escrow. The ledger
//! can't see a parcel, so this has to believe somebody. For a while that is the buyer, who can
//! say that nothing came even if it did. An honest shop with a lying buyer loses the goods.
//! Shops outside a blockchain have the same trouble, and a judge would be one way out of it.
//!
//! What a buyer has to know: money that nobody asks for goes to the shop in the end.

use program::{Op, Value};
use program_book::ProgramId;
use program_text::{parse_long, read_form};
use signature::PublicKey;

/// What the first input says to do.
pub(crate) const STOCK: i64 = 1;
pub(crate) const ORDER: i64 = 2;
pub(crate) const ARRIVED: i64 = 3;
pub(crate) const MONEY_BACK: i64 = 4;
pub(crate) const BELONG: i64 = 5;
pub(crate) const SPEND: i64 = 6;

/// The slot with the number of the last order.
pub const ORDERS: u8 = 0;

/// The slot with the money that is earned and not spent. The rest that the shop holds is set
/// aside for orders.
pub const EARNED: u8 = 1;

/// The slot with the program that decides what happens to the earnings.
pub const OWNER: u8 = 2;

/// A shop that `keeper` looks after. A buyer can ask for their money back when `wait` seconds
/// have passed on the ledger's clock. When twice that has passed and they didn't, the keeper can
/// close the order.
///
/// Publish it with `Transaction::new_long_program`, because it doesn't fit in one message.
pub fn text(keeper: &PublicKey, wait: i64) -> String {
    let keeper: String = keeper.iter().map(|byte| format!("{:02x}", byte)).collect();
    format!(
        "
        coin  0  equal  require                      # only plain money here
        input 0  {ORDER}  equal  jump-if order
        paid  0  equal  require                      # nothing else costs money
        input 0  {ARRIVED}  equal  jump-if arrived
        input 0  {MONEY_BACK}  equal  jump-if money-back
        input 0  {SPEND}  equal  jump-if spend

        caller  {keeper}  equal  require             # the rest is for the keeper
        input 0  {BELONG}  equal  jump-if belong
        input 0  {STOCK}  equal  require

        # stock: an item, its price, and how many more there are
        0  input 2  less  require
        input 3  0  less  0  equal  require
        10  input 1  input 2  remember
        11  input 1  11  input 1  recall  input 3  add  remember
        jump done

        # say once which program the shop belongs to
        belong:
        load 2  0  equal  require
        input 1  store 2
        jump done

        # order: an item. the price has to be right, and there has to be one left
        order:
        0  paid  less  require
        paid  10  input 1  recall  equal  require
        0  11  input 1  recall  less  require
        0  now  less  require                        # without a clock nobody could wait
        11  input 1  11  input 1  recall  1  subtract  remember
        load 0  1  add  store 0
        20  load 0  caller  remember
        21  load 0  input 1  remember
        22  load 0  paid  remember
        23  load 0  now  {wait}  add  remember
        24  caller  load 0  remember
        jump done

        # arrived: an order. the buyer says so, or was silent for long enough
        arrived:
        20  input 1  recall  0  equal  0  equal  require   # it has to be open
        caller  20  input 1  recall  equal  jump-if earn
        caller  {keeper}  equal  require
        now  23  input 1  recall  {wait}  add  less  0  equal  require
        earn:
        load 1  22  input 1  recall  add  store 1
        jump close

        # money back: an order. the buyer has to wait first, and the keeper may offer it
        money-back:
        20  input 1  recall  0  equal  0  equal  require
        caller  {keeper}  equal  jump-if refund
        caller  20  input 1  recall  equal  require
        now  23  input 1  recall  less  0  equal  require
        refund:
        20  input 1  recall  22  input 1  recall  pay

        close:
        20  input 1  0  remember
        21  input 1  0  remember
        22  input 1  0  remember
        23  input 1  0  remember
        jump done

        # spend: a person and an amount. only the owner, and only what is earned
        spend:
        caller  load 2  equal  require
        load 1  input 2  less  0  equal  require
        load 1  input 2  subtract  store 1
        input 1  input 2  pay
        done:
        ",
        keeper = keeper,
        wait = wait,
        STOCK = STOCK,
        ORDER = ORDER,
        ARRIVED = ARRIVED,
        MONEY_BACK = MONEY_BACK,
        BELONG = BELONG,
        SPEND = SPEND
    )
}

/// What is different from one shop to the next.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Rules {
    pub keeper: PublicKey,
    pub wait: i64,
}

/// The rules of a shop. None if any step is not the way `text` has it.
pub fn rules_of(code: &[Op]) -> Option<Rules> {
    // These two are nowhere else in the text.
    let (keeper, wait) = (PublicKey::clone_from_slice(&[1; 32]), i64::min_value());
    let form = parse_long(&text(&keeper, wait)).expect("the text is a program");
    let found = read_form(code, &form, &[Value::Person(keeper), Value::Number(wait)])?;
    match (found[0], found[1]) {
        (Value::Person(keeper), Value::Number(wait)) => Some(Rules { keeper, wait }),
        _ => None,
    }
}

/// What the keeper says to sell `more` of an item at this price. For something that got lost on
/// the way the keeper has to do this too, since the shop can't know if it came back.
pub fn stock(item: i64, price: i64, more: i64) -> Vec<Value> {
    numbers(&[STOCK, item, price, more])
}

/// What a buyer says, with the price as the money that goes with the call.
pub fn order(item: i64) -> Vec<Value> {
    numbers(&[ORDER, item])
}

/// What a buyer says when an order came. Much later the keeper can say it for them.
pub fn arrived(order: i64) -> Vec<Value> {
    numbers(&[ARRIVED, order])
}

/// What a buyer says when an order didn't come in time.
pub fn money_back(order: i64) -> Vec<Value> {
    numbers(&[MONEY_BACK, order])
}

/// What the keeper says once. After that only this program can spend the earnings.
pub fn belong_to(owner: ProgramId) -> Vec<Value> {
    vec![Value::Number(BELONG), Value::Coin(owner)]
}

/// What that program says to pay somebody out of the earnings.
pub fn spend(to: PublicKey, tokens: i64) -> Vec<Value> {
    vec![Value::Number(SPEND), Value::Person(to), Value::Number(tokens)]
}

/// Where the shop keeps the price of an item. It is zero if there never was one.
pub fn price_of(item: i64) -> (Value, Value) {
    (Value::Number(10), Value::Number(item))
}

/// Where it keeps how many are left.
pub fn left_of(item: i64) -> (Value, Value) {
    (Value::Number(11), Value::Number(item))
}

/// Where it keeps who made an order. It is zero once the order is closed.
pub fn buyer_of(order: i64) -> (Value, Value) {
    (Value::Number(20), Value::Number(order))
}

/// Where it keeps the money that is set aside for an order.
pub fn paid_for(order: i64) -> (Value, Value) {
    (Value::Number(22), Value::Number(order))
}

/// Where it keeps the number of somebody's newest order, open or closed.
pub fn newest_order_of(buyer: PublicKey) -> (Value, Value) {
    (Value::Number(24), Value::Person(buyer))
}

fn numbers(numbers: &[i64]) -> Vec<Value> {
    numbers.iter().cloned().map(Value::Number).collect()
}
