// Handles message type: D

use crate::{
    cursor::Cursor,
    protocol::{error::DecodeError, messages::Decode, types::OrderRef},
};

pub struct OrderDelete {
    pub order_reference: OrderRef,
}

impl Decode for OrderDelete {
    const BODY_LEN: usize = 8;
    const TYPE: u8 = b'D';

    fn decode_body(cursor: &mut Cursor) -> Result<Self, DecodeError> {
        let order_reference = OrderRef(cursor.read_u64()?);

        Ok(Self { order_reference })
    }
}
