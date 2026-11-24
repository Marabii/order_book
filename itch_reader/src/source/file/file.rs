// For reading NASDAQ exchange from a file

use std::fs::File;

use anyhow::Result;
use memmap2::Mmap;

use crate::{
    book::BookManager,
    cursor::Cursor,
    protocol::Message,
    source::{RunOrderBook, Stats, framing::read_message_block},
};

pub struct FileReplay;

impl RunOrderBook for FileReplay {
    fn run(&mut self, source: String, book_manager: &mut BookManager) -> Result<Stats> {
        let file = File::open(source)?;
        let mmap = unsafe { Mmap::map(&file)? };
        let raw_binary = &mmap[..];
        let mut cursor = Cursor::new(raw_binary);

        while !cursor.is_empty() {
            let message_block = read_message_block(&mut cursor)?;
            let message = Message::decode(message_block)?;
            book_manager.apply(message)?;
        }

        Ok(Stats::default())
    }
}
