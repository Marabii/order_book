use std::collections::btree_map::Entry;
use std::{collections::BTreeMap, fmt::Display};

use crate::protocol::Stock;
use crate::{
    book::error::BookError,
    protocol::{Price, Shares, Side},
};

pub struct OrderBook {
    pub stock: Stock,
    pub bids: BTreeMap<Price, Shares>,
    pub asks: BTreeMap<Price, Shares>,
}

impl OrderBook {
    fn levels_mut(&mut self, side: Side) -> &mut BTreeMap<Price, Shares> {
        match side {
            Side::Buy => &mut self.bids,
            Side::Sell => &mut self.asks,
        }
    }

    pub fn add(&mut self, side: Side, price: Price, shares: Shares) {
        *self.levels_mut(side).entry(price).or_insert(Shares(0)) += shares;
    }

    pub fn remove(&mut self, side: Side, price: Price, shares: Shares) -> Result<(), BookError> {
        let stock = self.stock;
        let levels = self.levels_mut(side);

        match levels.entry(price) {
            Entry::Occupied(mut entry) => match entry.get().checked_sub(shares) {
                Some(v) if v.0 == 0 => {
                    entry.remove();
                }

                Some(v) => {
                    *entry.get_mut() = v;
                }

                None => {
                    return Err(BookError::LevelUnderflow {
                        stock,
                        side,
                        price,
                        level: *entry.get(),
                        removing: shares,
                    });
                }
            },
            Entry::Vacant(_) => {
                return Err(BookError::MissingLevel { stock, side, price });
            }
        }

        Ok(())
    }

    pub fn best_bid(&self) -> Option<(Price, Shares)> {
        if let Some((price, shares)) = self.bids.last_key_value() {
            return Some((price.clone(), shares.clone()));
        }

        None
    }

    pub fn best_ask(&self) -> Option<(Price, Shares)> {
        if let Some((price, shares)) = self.asks.first_key_value() {
            return Some((price.clone(), shares.clone()));
        }

        None
    }
}

impl Display for OrderBook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let top_5_bids: String = self
            .bids
            .iter()
            .rev()
            .take(5)
            .enumerate()
            .map(|(index, (price, shares))| {
                format!(
                    "#{} highest bid | Quantity {} | Price {}\n",
                    index + 1,
                    shares.0,
                    price
                )
            })
            .collect();

        let top_5_asks: String = self
            .asks
            .iter()
            .take(5)
            .enumerate()
            .map(|(index, (price, shares))| {
                format!(
                    "#{} lowest ask | Quantity {} | Price {}\n",
                    index + 1,
                    shares.0,
                    price
                )
            })
            .collect();

        write!(f, "{}", top_5_bids)?;
        write!(f, "{}", top_5_asks)
    }
}
