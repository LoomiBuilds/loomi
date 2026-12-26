//! The `auction` module is a program written in plain words, ready to be published. Nothing in
//! the accountant knows about auctions. All the rules are in the text below.

use chrono::prelude::*;
use signature::PublicKey;

/// An auction for `seller` that takes bids until `ends`. Calling it with money is a bid, and
/// whoever was outbid gets theirs back. From `ends` on, calling it without money closes it and
/// pays the seller. Anyone may do that, so nobody can hold up the end by staying away.
///
/// Slot 0 is the best bid, slot 1 is who made it, and slot 2 is one once the auction is closed.
pub fn text(seller: &PublicKey, ends: DateTime<Utc>) -> String {
    let seller: String = seller.iter().map(|byte| format!("{:02x}", byte)).collect();
    format!(
        "
        load 2  0  equal  require        # it hasn't been closed before
        now  {ends}  less  jump-if bid

        paid  0  equal  require          # too late to bid
        {seller}  load 0  pay
        1  store 2
        jump done

        bid:
        load 0  paid  less  require      # it has to beat the best one
        load 0  0  equal  jump-if keep   # nobody to pay back yet
        load 1  load 0  pay
        keep:
        paid  store 0
        caller  store 1
        done:
        ",
        ends = ends.timestamp(),
        seller = seller
    )
}
