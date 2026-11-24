// Handles message types: A, F

use crate::{
    cursor::Cursor,
    protocol::{
        error::DecodeError,
        messages::Decode,
        types::{Mpid, OrderRef, Price, Shares, Side, Stock},
    },
};

pub struct AddOrder {
    pub order_reference: OrderRef,
    pub side: Side,
    pub shares: Shares,
    pub stock: Stock,
    pub price: Price,
}

impl Decode for AddOrder {
    const BODY_LEN: usize = 25;
    const TYPE: u8 = b'A';

    fn decode_body(cursor: &mut Cursor) -> Result<Self, DecodeError> {
        let order_reference = OrderRef(cursor.read_u64()?);
        let side = if cursor.read_u8()? == b'B' {
            Side::Buy
        } else {
            Side::Sell
        };

        let shares = Shares(cursor.read_u32()?);
        let stock = Stock(cursor.read_array()?);
        let price = Price(cursor.read_u32()?);

        Ok(Self {
            order_reference,
            side,
            shares,
            stock,
            price,
        })
    }
}

pub struct AddOrderWithMpid {
    pub add_order: AddOrder,
    attribution: Mpid,
}

impl Decode for AddOrderWithMpid {
    const BODY_LEN: usize = 29;
    const TYPE: u8 = b'F';

    fn decode_body(cursor: &mut Cursor) -> Result<Self, DecodeError> {
        let add_order = AddOrder::decode_body(cursor)?;
        let attribution = Mpid(cursor.read_array()?);

        Ok(Self {
            attribution,
            add_order,
        })
    }
}
