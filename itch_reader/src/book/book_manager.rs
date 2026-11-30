use std::collections::BTreeMap;

use rustc_hash::FxHashMap;

use crate::{
    book::{error::BookError, order_book::OrderBook},
    protocol::{
        AddOrder, AddOrderWithMpid, ItchMessage, Message, OrderCancel, OrderDelete, OrderExecuted,
        OrderExecutedWithPrice, OrderRef, OrderReplace, Price, Shares, Side, Stock, StockLocate,
    },
};

const ORDER_BOOK_INITIAL_SIZE: usize = u16::MAX as usize + 1; // Stock locate is u16.
const ORDERS_INITIAL_SIZE: usize = 1_000_000;

struct Order {
    price: Price,
    shares: Shares,
    side: Side,
}

pub struct BookManager {
    order_book: Vec<Option<OrderBook>>,
    orders: FxHashMap<OrderRef, Order>,
}

impl BookManager {
    pub fn new() -> Self {
        Self {
            order_book: (0..ORDER_BOOK_INITIAL_SIZE).map(|_| None).collect(),
            orders: FxHashMap::with_capacity_and_hasher(ORDERS_INITIAL_SIZE, Default::default()),
        }
    }

    /// Number of resting orders currently tracked.
    pub fn live_orders(&self) -> usize {
        self.orders.len()
    }

    /// Number of stocks that have an order book (i.e. seen in a Stock Directory message).
    pub fn active_books(&self) -> usize {
        self.order_book.iter().filter(|b| b.is_some()).count()
    }

    /// Total number of non-empty price levels across all books, both sides.
    pub fn price_levels(&self) -> usize {
        self.order_book
            .iter()
            .flatten()
            .map(|b| b.bids.len() + b.asks.len())
            .sum()
    }

    pub fn apply(&mut self, message: Message) -> Result<(), BookError> {
        match message.itch_message {
            ItchMessage::StockDirectory { stock_directory } => {
                self.add_stock(message.msg_header.stock_locate, stock_directory.stock);
            }

            ItchMessage::AddOrder {
                add_order:
                    AddOrder {
                        order_reference,
                        side,
                        shares,
                        price,
                        ..
                    },
            }
            | ItchMessage::AddOrderWithMpid {
                order_with_mpid:
                    AddOrderWithMpid {
                        add_order:
                            AddOrder {
                                order_reference,
                                side,
                                shares,
                                price,
                                ..
                            },
                        ..
                    },
            } => {
                self.add_order(
                    message.msg_header.stock_locate,
                    order_reference,
                    side,
                    price,
                    shares,
                )?;
            }

            ItchMessage::OrderExecuted {
                execution:
                    OrderExecuted {
                        order_reference,
                        shares_executed: shares,
                        ..
                    },
            }
            | ItchMessage::OrderExecutedWithPrice {
                execution_with_price:
                    OrderExecutedWithPrice {
                        execution:
                            OrderExecuted {
                                order_reference,
                                shares_executed: shares,
                                ..
                            },
                        ..
                    },
            }
            | ItchMessage::OrderCancel {
                order_cancel:
                    OrderCancel {
                        order_reference,
                        shares_cancelled: shares,
                    },
            } => self.reduce_order(message.msg_header.stock_locate, order_reference, shares)?,

            ItchMessage::OrderDelete {
                order_delete: OrderDelete { order_reference },
            } => {
                self.delete_order(order_reference.clone(), message.msg_header.stock_locate)?;
            }

            ItchMessage::OrderReplace {
                order_replace:
                    OrderReplace {
                        old_order_reference,
                        new_order_reference,
                        new_shares,
                        new_price,
                    },
            } => self.replace_order(
                old_order_reference,
                new_order_reference,
                new_shares,
                new_price,
                message.msg_header.stock_locate,
            )?,

            _ => {}
        };

        Ok(())
    }

    fn reduce_order(
        &mut self,
        stock_locate: StockLocate,
        order_reference: OrderRef,
        shares: Shares,
    ) -> Result<(), BookError> {
        let order = self
            .orders
            .get(&order_reference)
            .ok_or(BookError::UnknownOrder(order_reference))?;
        let (side, price) = (order.side, order.price);

        let remaining = order
            .shares
            .checked_sub(shares)
            .ok_or(BookError::OrderUnderflow {
                order_reference,
                order_shares: order.shares,
                removing: shares,
            })?;

        self.order_book[stock_locate.index()]
            .as_mut()
            .ok_or(BookError::UnknownStockLocate(stock_locate))?
            .remove(side, price, shares)?;

        if remaining.0 == 0 {
            self.orders.remove(&order_reference);
        } else if let Some(order) = self.orders.get_mut(&order_reference) {
            order.shares = remaining;
        }

        Ok(())
    }

    fn add_order(
        &mut self,
        stock_locate: StockLocate,
        order_reference: OrderRef,
        side: Side,
        price: Price,
        shares: Shares,
    ) -> Result<(), BookError> {
        self.order_book[stock_locate.index()]
            .as_mut()
            .ok_or(BookError::UnknownStockLocate(stock_locate))?
            .add(side, price, shares);

        self.orders.insert(
            order_reference,
            Order {
                price,
                shares,
                side,
            },
        );

        Ok(())
    }

    fn delete_order(
        &mut self,
        order_reference: OrderRef,
        stock_locate: StockLocate,
    ) -> Result<(), BookError> {
        let shares = self
            .orders
            .get(&order_reference)
            .ok_or(BookError::UnknownOrder(order_reference))?
            .shares;

        self.reduce_order(stock_locate, order_reference, shares)
    }

    fn replace_order(
        &mut self,
        old_order_reference: OrderRef,
        new_order_reference: OrderRef,
        new_shares: Shares,
        new_price: Price,
        stock_locate: StockLocate,
    ) -> Result<(), BookError> {
        let old_side = match self.orders.get(&old_order_reference) {
            Some(v) => v.side,
            None => return Err(BookError::UnknownOrder(old_order_reference)),
        };

        self.delete_order(old_order_reference, stock_locate)?;
        self.add_order(
            stock_locate,
            new_order_reference,
            old_side,
            new_price,
            new_shares,
        )?;
        Ok(())
    }

    fn add_stock(&mut self, stock_locate: StockLocate, stock: Stock) {
        self.order_book[stock_locate.0 as usize] = Some(OrderBook {
            stock,
            asks: BTreeMap::new(),
            bids: BTreeMap::new(),
        });
    }
}
