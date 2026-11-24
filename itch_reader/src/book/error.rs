use std::fmt::Display;

use crate::protocol::{OrderRef, Price, Shares, Side, Stock, StockLocate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookError {
    UnknownStockLocate(StockLocate),
    UnknownOrder(OrderRef),
    OrderUnderflow {
        order_reference: OrderRef,
        order_shares: Shares, // Shares currently remaining on the order.
        removing: Shares,     // The number of shares we tried to subtract.
    },
    DuplicateOrder(OrderRef),
    MissingLevel {
        stock: Stock,
        side: Side,
        price: Price,
    },
    LevelUnderflow {
        stock: Stock,
        side: Side,
        price: Price,
        level: Shares,    // Total shares currently sitting at that price level.
        removing: Shares, // The number of shares we tried to subtract.
    },
}

impl Display for BookError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BookError::UnknownStockLocate(locate) => {
                write!(f, "no order book for stock locate {}", locate.0)
            }
            BookError::UnknownOrder(order_ref) => {
                write!(f, "unknown order reference {}", order_ref.0)
            }
            BookError::OrderUnderflow {
                order_reference,
                order_shares,
                removing,
            } => write!(
                f,
                "order {} has {} shares, cannot remove {}",
                order_reference.0, order_shares.0, removing.0
            ),
            BookError::DuplicateOrder(order_ref) => {
                write!(f, "duplicate order reference {}", order_ref.0)
            }
            BookError::MissingLevel { stock, side, price } => {
                write!(f, "{stock}: no {side:?} level at price {price}")
            }
            BookError::LevelUnderflow {
                stock,
                side,
                price,
                level,
                removing,
            } => write!(
                f,
                "{stock}: {side:?} level at {price} has {} shares, cannot remove {}",
                level.0, removing.0
            ),
        }
    }
}

impl std::error::Error for BookError {}
