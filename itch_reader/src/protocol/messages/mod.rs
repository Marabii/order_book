mod add_order;
mod order_cancel;
mod order_delete;
mod order_executed;
mod order_replace;
mod stock_directory;

pub use add_order::{AddOrder, AddOrderWithMpid};
pub use order_cancel::OrderCancel;
pub use order_delete::OrderDelete;
pub use order_executed::{OrderExecuted, OrderExecutedWithPrice};
pub use order_replace::OrderReplace;
pub use stock_directory::StockDirectory;

use crate::{
    cursor::Cursor,
    protocol::{
        error::DecodeError,
        types::{StockLocate, Timestamp},
    },
};

// 10 bytes right after the message type.
pub struct MessageHeader {
    pub stock_locate: StockLocate,
    tracking_number: u16, // ignored.
    pub timestamp: Timestamp,
}

pub enum ItchMessage {
    StockDirectory {
        stock_directory: StockDirectory,
    },
    AddOrder {
        add_order: AddOrder,
    },
    AddOrderWithMpid {
        order_with_mpid: AddOrderWithMpid,
    },
    OrderExecuted {
        execution: OrderExecuted,
    },
    OrderExecutedWithPrice {
        execution_with_price: OrderExecutedWithPrice,
    },
    OrderCancel {
        order_cancel: OrderCancel,
    },
    OrderDelete {
        order_delete: OrderDelete,
    },
    OrderReplace {
        order_replace: OrderReplace,
    },
    Other,
}

pub struct Message {
    pub msg_header: MessageHeader,
    pub itch_message: ItchMessage,
}

trait Decode: Sized {
    const TYPE: u8; // msg type
    const BODY_LEN: usize; // number of bytes after the 11 byte shared beginning: Type, Stock locate, Tracking number, Timestamp

    fn decode_body(cursor: &mut Cursor) -> Result<Self, DecodeError>;
}

impl Message {
    // Takes in one message in bytes and outputs its typed form.
    pub fn decode(message: &[u8]) -> Result<Self, DecodeError> {
        let msg_len = message.len();
        let mut cursor = Cursor::new(message);

        let msg_type_u8 = cursor.read_u8()?;
        let msg_header = MessageHeader::decode(&mut cursor)?;

        Ok(match msg_type_u8 {
            b'R' => Message {
                msg_header,
                itch_message: ItchMessage::StockDirectory {
                    stock_directory: Message::decode_as(msg_len, msg_type_u8, &mut cursor)?,
                },
            },

            b'A' => Message {
                msg_header,
                itch_message: ItchMessage::AddOrder {
                    add_order: Message::decode_as(msg_len, msg_type_u8, &mut cursor)?,
                },
            },

            b'F' => Message {
                msg_header,
                itch_message: ItchMessage::AddOrderWithMpid {
                    order_with_mpid: Message::decode_as(msg_len, msg_type_u8, &mut cursor)?,
                },
            },

            b'E' => Message {
                msg_header,
                itch_message: ItchMessage::OrderExecuted {
                    execution: Message::decode_as(msg_len, msg_type_u8, &mut cursor)?,
                },
            },

            b'C' => Message {
                msg_header,
                itch_message: ItchMessage::OrderExecutedWithPrice {
                    execution_with_price: Message::decode_as(msg_len, msg_type_u8, &mut cursor)?,
                },
            },

            b'X' => Message {
                msg_header,
                itch_message: ItchMessage::OrderCancel {
                    order_cancel: Message::decode_as(msg_len, msg_type_u8, &mut cursor)?,
                },
            },

            b'D' => Message {
                msg_header,
                itch_message: ItchMessage::OrderDelete {
                    order_delete: Message::decode_as(msg_len, msg_type_u8, &mut cursor)?,
                },
            },

            b'U' => Message {
                msg_header,
                itch_message: ItchMessage::OrderReplace {
                    order_replace: Message::decode_as(msg_len, msg_type_u8, &mut cursor)?,
                },
            },

            _ => Message {
                msg_header,
                itch_message: ItchMessage::Other,
            },
        })
    }

    // helper:
    fn decode_as<T: Decode>(
        msg_len: usize,
        msg_type_u8: u8,
        cursor: &mut Cursor,
    ) -> Result<T, DecodeError> {
        if msg_len != 11 + T::BODY_LEN {
            return Err(DecodeError::LengthMismatch {
                message_type: msg_type_u8,
                expected: 11 + T::BODY_LEN,
                actual: msg_len,
            });
        }

        let body = T::decode_body(cursor)?;

        assert!(
            cursor.is_empty(),
            "message type {:?} left {} unread bytes (BODY_LEN or decode_body is wrong)",
            T::TYPE as char,
            cursor.len()
        );

        Ok(body)
    }
}

impl MessageHeader {
    // Reads the next 10 bytes after the type byte and parses them into a MessageHeader instance.
    fn decode(cursor: &mut Cursor) -> Result<Self, DecodeError> {
        let stock_locate: StockLocate = StockLocate(cursor.read_u16()?);
        let tracking_number: u16 = cursor.read_u16()?;
        let timestamp: Timestamp = Timestamp(cursor.read_u48()?);

        Ok(Self {
            stock_locate,
            tracking_number,
            timestamp,
        })
    }
}
