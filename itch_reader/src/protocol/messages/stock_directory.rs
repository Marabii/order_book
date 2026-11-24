use crate::{
    cursor::Cursor,
    protocol::{error::DecodeError, messages::Decode, types::Stock},
};

pub struct StockDirectory {
    pub stock: Stock,
}

impl Decode for StockDirectory {
    const BODY_LEN: usize = 28;
    const TYPE: u8 = b'R';

    fn decode_body(cursor: &mut Cursor) -> Result<Self, DecodeError> {
        let stock = Stock(cursor.read_array()?);
        cursor.skip(Self::BODY_LEN - 8); // Skip the rest since we don't need it.

        Ok(Self { stock })
    }
}
