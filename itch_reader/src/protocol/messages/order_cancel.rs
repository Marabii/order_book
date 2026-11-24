// Handles message type: X

use crate::{
    cursor::Cursor,
    protocol::{
        error::DecodeError,
        messages::Decode,
        types::{OrderRef, Shares},
    },
};

pub struct OrderCancel {
    pub order_reference: OrderRef,
    pub shares_cancelled: Shares,
}

impl Decode for OrderCancel {
    const BODY_LEN: usize = 12;
    const TYPE: u8 = b'X';

    fn decode_body(cursor: &mut Cursor) -> Result<Self, DecodeError> {
        let order_reference = OrderRef(cursor.read_u64()?);
        let shares_cancelled = Shares(cursor.read_u32()?);

        Ok(Self {
            order_reference,
            shares_cancelled,
        })
    }
}
