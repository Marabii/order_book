// Handles message type: U

use crate::{
    cursor::Cursor,
    protocol::{
        error::DecodeError,
        messages::Decode,
        types::{OrderRef, Price, Shares},
    },
};

pub struct OrderReplace {
    pub old_order_reference: OrderRef,
    pub new_order_reference: OrderRef,
    pub new_shares: Shares,
    pub new_price: Price,
}

impl Decode for OrderReplace {
    const BODY_LEN: usize = 24;
    const TYPE: u8 = b'U';

    fn decode_body(cursor: &mut Cursor) -> Result<Self, DecodeError> {
        let old_order_reference = OrderRef(cursor.read_u64()?);
        let new_order_reference = OrderRef(cursor.read_u64()?);
        let new_shares = Shares(cursor.read_u32()?);
        let new_price = Price(cursor.read_u32()?);

        Ok(Self {
            old_order_reference,
            new_order_reference,
            new_shares,
            new_price,
        })
    }
}
