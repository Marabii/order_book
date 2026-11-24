use crate::cursor::Cursor;
use anyhow::Result;

pub struct Packet<'a> {
    pub session: [u8; 10],
    pub sequence_number: u64,
    pub message_count: u16,
    pub cursor: Cursor<'a>,
}

impl<'a> Packet<'a> {
    pub fn from_packet_raw(packet: &'a [u8]) -> Result<Self> {
        let mut cursor = Cursor::new(packet);
        let session: [u8; 10] = cursor.read_array()?;
        let sequence_number = cursor.read_u64()?;
        let message_count = cursor.read_u16()?;

        Ok(Self {
            session,
            sequence_number,
            message_count,
            cursor,
        })
    }
}
