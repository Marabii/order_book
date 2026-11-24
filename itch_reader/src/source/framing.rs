use crate::cursor::{Cursor, Truncated};

pub fn read_message_block<'a>(cursor: &mut Cursor<'a>) -> Result<&'a [u8], Truncated> {
    let msg_len = cursor.read_u16()?;
    Ok(cursor.read_bytes(msg_len as usize)?)
}
