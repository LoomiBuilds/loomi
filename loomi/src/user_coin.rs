//! The `user_coin` crate lets anyone make a coin of their own and send it with an ordinary
//! `Transaction`. Whoever makes a coin gets all of it, and no more can be made later.
//!
//! The idea is from Solana's token program: one shared set of rules for every coin, so making
//! a new one takes a transaction and no new code. There, each coin has an account of its own.
//! Here a coin is named by the signature of the transaction that made it, which is
//! already in the ledger and which the accountant never accepts twice.
//!
//! A coin can also have a name for people, see `coin_name`. Others can take the same one. So every coin gets a
//! number too, in the order in which they are in the ledger, the ones without a name as well. Everyone who reads the
//! same ledger comes to the same numbers. Nobody can choose one.

use coin_look::CoinLook;
use coin_name::CoinName;
use holding::Holding;
use market::{Closed, MarketBook, TradeError, PARTS};
use pool::{Order, Side, SUPPLY};
use signature::{PublicKey, Signature};
use std::collections::{HashMap, HashSet};

/// The signature of the transaction that made the coin.
pub type CoinId = Signature;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub enum CoinAction {
    /// Make a new coin. All of it goes to whoever signs.
    Create { supply: u64 },
    /// Move some of a coin from whoever signs to `to`.
    Send {
        coin: CoinId,
        amount: u64,
        to: PublicKey,
    },
    /// Set some of a coin aside for whoever pays `price` in ordinary tokens. The signature of
    /// this transaction becomes the offer's name.
    Offer {
        coin: CoinId,
        amount: u64,
        price: i64,
    },
    /// Take an offer. The transaction's `tokens` have to be exactly its price.
    Buy { offer: Signature },
    /// Take back an offer of your own that nobody bought.
    Withdraw { offer: Signature },
    /// Make a new coin that has a name. This is the last one here, so that the others are still written like before.
    /// It counts from `versions::NAMED_COINS` on.
    CreateNamed { supply: u64, name: CoinName },
    /// Make a new coin, and its `market` with all of it inside. The maker can say and show something about it. This one and the next two count from
    /// `versions::MARKETS` on.
    CreateWithMarket { supply: u64, name: CoinName, look: CoinLook },
    /// Bring the transaction's `tokens` to the market of a coin, and get coins. Whoever signs wants at least
    /// `least` of them, and it has to be settled in the turn `last` or before.
    MarketBuy { coin: CoinId, least: u64, last: u64 },
    /// Bring some of a coin to its market, and get at least `least` ordinary tokens.
    MarketSell { coin: CoinId, amount: u64, least: u64, last: u64 },
}

impl CoinAction {
    /// Check what can be checked without knowing who has what.
    pub fn verify(&self) -> bool {
        match *self {
            CoinAction::Create { supply } => supply > 0,
            CoinAction::CreateNamed { supply, ref name } => supply > 0 && name.check().is_ok(),
            CoinAction::CreateWithMarket { supply, ref name, ref look } => {
                supply >= SUPPLY.0 && supply <= SUPPLY.1 && name.check().is_ok() && look.check().is_ok()
            }
            CoinAction::MarketBuy { least, .. } => least > 0 && least <= SUPPLY.1,
            CoinAction::MarketSell { amount, least, .. } => amount > 0 && least > 0,
            CoinAction::Send { amount, .. } => amount > 0,
            CoinAction::Offer { amount, price, .. } => amount > 0 && price > 0,
            CoinAction::Buy { .. } | CoinAction::Withdraw { .. } => true,
        }
    }
}

/// Coins that are set aside until someone pays the price.
struct Offer {
    seller: PublicKey,
    coin: CoinId,
    amount: u64,
    price: i64,
}

/// What the ledger says about a coin since it was made. None of this ever changes.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct MadeCoin {
    pub id: CoinId,
    /// The first coin of the network has number 1.
    pub number: u64,
    pub maker: PublicKey,
    pub supply: u64,
    /// The coins that were made before there were names have none.
    pub name: Option<CoinName>,
    /// What the maker said and showed. Only coins with a market have it.
    pub look: Option<CoinLook>,
}

/// Who has how much of each coin that people made, and what is for sale.
///
/// Trading in one step, so that nobody has to go first, is called an atomic swap. Exchanges
/// that run on Solana, such as Serum, match offers the same way in spirit, with far more to
/// them. Here a buyer picks one offer and takes all of it.
#[derive(Default)]
pub struct CoinBook {
    balances: HashMap<(CoinId, PublicKey), u64>,
    offers: HashMap<Signature, Offer>,
    /// The coins in there belong to nobody either.
    markets: MarketBook,
    /// In the order in which they were made, and where to find each. This isn't in the tree that the votes cover,
    /// because it can be worked out from the ledger.
    made: Vec<MadeCoin>,
    places: HashMap<CoinId, usize>,
    /// Whose balance changed since `take_changed`.
    changed: HashSet<(CoinId, PublicKey)>,
}

impl CoinBook {
    pub fn balance(&self, coin: &CoinId, owner: &PublicKey) -> u64 {
        self.balances.get(&(*coin, *owner)).cloned().unwrap_or(0)
    }

    /// Who has how much of what. Coins in an offer belong to nobody until it is closed.
    pub fn iter<'a>(&'a self) -> impl Iterator<Item = (CoinId, PublicKey, u64)> + 'a {
        self.balances.iter().map(|(&(coin, owner), amount)| (coin, owner, *amount))
    }

    /// All coins that people made, the oldest first.
    pub fn made(&self) -> &[MadeCoin] {
        &self.made
    }

    pub fn about(&self, coin: &CoinId) -> Option<&MadeCoin> {
        self.places.get(coin).map(|place| &self.made[*place])
    }

    /// Every coin with this ticker, the oldest first. The oldest isn't more real than the others.
    pub fn with_ticker(&self, ticker: &str) -> Vec<&MadeCoin> {
        let has_it = |coin: &&MadeCoin| coin.name.as_ref().map_or(false, |name| name.ticker() == ticker);
        self.made.iter().filter(has_it).collect()
    }

    /// How many of this coin are in offers now.
    pub fn in_offers(&self, coin: &CoinId) -> u64 {
        self.offers.values().filter(|offer| offer.coin == *coin).map(|offer| offer.amount).sum()
    }

    pub fn markets(&self) -> &MarketBook {
        &self.markets
    }

    /// Make a coin together with its market. The caller checks that the signature `id` hasn't been used
    /// before. Returns false, and changes nothing, if there can't be a market for so many.
    pub fn open_market(
        &mut self,
        id: CoinId,
        maker: PublicKey,
        supply: u64,
        name: CoinName,
        look: CoinLook,
        turn: u64,
    ) -> bool {
        let is_open = self.markets.open(id, maker, supply, turn);
        if is_open {
            self.note(id, maker, supply, Some(name), Some(look));
        }
        is_open
    }

    /// Bring something to a market. If these are threads, the caller takes them away from `from`.
    pub fn trade(
        &mut self,
        from: &PublicKey,
        coin: CoinId,
        order: Order,
        last: u64,
        turn: u64,
    ) -> Result<(), TradeError> {
        if order.side == Side::Sell && self.balance(&coin, from) < order.brings {
            return Err(TradeError::NotEnough);
        }
        self.markets.add(coin, *from, order, last, turn)?;
        if order.side == Side::Sell {
            self.take(coin, from, order.brings);
        }
        Ok(())
    }

    /// See `MarketBook::count_in_looms`.
    pub(crate) fn count_in_looms(&mut self) {
        self.markets.count_in_looms();
    }

    /// See `MarketBook::settle_every_turn`.
    pub(crate) fn settle_every_turn(&mut self) {
        self.markets.settle_every_turn();
    }

    /// Settle what is due in the markets, and hand out the coins. The threads are for the caller to hand out.
    pub fn end_turn(&mut self, turn: u64) -> Vec<Closed> {
        let done = self.markets.end_turn(turn);
        for settled in done.iter().flat_map(|closed| &closed.orders).filter(|settled| settled.coins() > 0) {
            self.give(settled.coin, settled.owner, settled.coins());
        }
        done
    }

    /// Everything of a new coin goes to whoever made it.
    fn make(&mut self, id: CoinId, maker: PublicKey, supply: u64, name: Option<CoinName>) {
        self.note(id, maker, supply, name, None);
        self.set(id, maker, supply);
    }

    fn note(
        &mut self,
        id: CoinId,
        maker: PublicKey,
        supply: u64,
        name: Option<CoinName>,
        look: Option<CoinLook>,
    ) {
        // The accountant never does this twice. A checker that reads a broken ledger might.
        if !self.places.contains_key(&id) {
            self.places.insert(id, self.made.len());
            let number = self.made.len() as u64 + 1;
            self.made.push(MadeCoin { id, number, maker, supply, name, look });
        }
    }

    /// What may have changed since the last time that somebody asked.
    pub(crate) fn take_changed<'a>(&'a mut self) -> impl Iterator<Item = Holding> + 'a {
        let markets = self.markets.take_changed().into_iter()
            .flat_map(|coin| PARTS.iter().map(move |part| Holding::Market { coin, part: *part }));
        self.changed.drain().map(|(coin, owner)| Holding::Coin { coin, owner }).chain(markets)
    }

    fn set(&mut self, coin: CoinId, owner: PublicKey, amount: u64) {
        self.balances.insert((coin, owner), amount);
        self.changed.insert((coin, owner));
    }

    /// Carry out an action signed by `from` in a transaction with the signature `sig`.
    /// The caller checks that signature, and that it hasn't been used before.
    /// Returns false, and changes nothing, if `from` doesn't have enough.
    /// Buying and withdrawing aren't done here. See `close_offer`. Neither is what has to do with a market,
    /// because that depends on the turn. See `open_market` and `trade`.
    pub fn apply(&mut self, from: &PublicKey, sig: &Signature, action: &CoinAction) -> bool {
        match *action {
            CoinAction::Create { supply } => self.make(*sig, *from, supply, None),
            CoinAction::CreateNamed { supply, ref name } => self.make(*sig, *from, supply, Some(name.clone())),
            CoinAction::Send { coin, amount, to } => {
                if !self.take(coin, from, amount) {
                    return false;
                }
                self.give(coin, to, amount);
            }
            CoinAction::Offer {
                coin,
                amount,
                price,
            } => {
                if !self.take(coin, from, amount) {
                    return false;
                }
                let offer = Offer {
                    seller: *from,
                    coin,
                    amount,
                    price,
                };
                self.offers.insert(*sig, offer);
            }
            CoinAction::Buy { .. } | CoinAction::Withdraw { .. } => return false,
            CoinAction::CreateWithMarket { .. }
            | CoinAction::MarketBuy { .. }
            | CoinAction::MarketSell { .. } => return false,
        }
        true
    }

    /// Hand the coins of an offer to `from`, and return the seller. With `paid`, it has to be
    /// the price, and the caller pays it to the seller. Without, only the seller may do this.
    /// Returns None, and changes nothing, if there is no such offer.
    pub fn close_offer(
        &mut self,
        id: &Signature,
        from: &PublicKey,
        paid: Option<i64>,
    ) -> Option<PublicKey> {
        let allowed = self.offers.get(id).map_or(false, |offer| match paid {
            Some(tokens) => tokens == offer.price,
            None => *from == offer.seller,
        });
        if !allowed {
            return None;
        }
        let offer = self.offers.remove(id)?;
        self.give(offer.coin, *from, offer.amount);
        Some(offer.seller)
    }

    /// Returns false, and takes nothing, if `from` doesn't have enough.
    pub(crate) fn take(&mut self, coin: CoinId, from: &PublicKey, amount: u64) -> bool {
        match self.balance(&coin, from).checked_sub(amount) {
            Some(left) => {
                self.set(coin, *from, left);
                true
            }
            None => false,
        }
    }

    /// This can't overflow. A coin's balances, its offers, what programs hold of it and what is in its
    /// market add up to its supply.
    pub(crate) fn give(&mut self, coin: CoinId, to: PublicKey, amount: u64) {
        let has = self.balance(&coin, &to);
        self.set(coin, to, has + amount);
    }
}
