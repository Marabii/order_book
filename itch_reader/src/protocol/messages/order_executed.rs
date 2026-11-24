use crate::{
    cursor::Cursor,
    protocol::{
        error::DecodeError,
        messages::Decode,
        types::{MatchNumber, OrderRef, Price, Shares},
    },
};

pub struct OrderExecuted {
    pub order_reference: OrderRef,
    pub shares_executed: Shares,
    match_number: MatchNumber,
}

impl Decode for OrderExecuted {
    const BODY_LEN: usize = 20;
    const TYPE: u8 = b'E';

    fn decode_body(cursor: &mut Cursor) -> Result<Self, DecodeError> {
        let order_reference = OrderRef(cursor.read_u64()?);
        let shares_executed = Shares(cursor.read_u32()?);
        let match_number = MatchNumber(cursor.read_u64()?);

        Ok(Self {
            shares_executed,
            order_reference,
            match_number,
        })
    }
}

pub struct OrderExecutedWithPrice {
    pub execution: OrderExecuted,
    is_printable: bool,
    exec_price: Price,
}

impl Decode for OrderExecutedWithPrice {
    const BODY_LEN: usize = 25;
    const TYPE: u8 = b'C';

    fn decode_body(cursor: &mut Cursor) -> Result<Self, DecodeError> {
        let execution = OrderExecuted::decode_body(cursor)?;
        let is_printable = if cursor.read_u8()? == b'Y' {
            true
        } else {
            false
        };

        let exec_price = Price(cursor.read_u32()?);

        Ok(Self {
            execution,
            is_printable,
            exec_price,
        })
    }
}
