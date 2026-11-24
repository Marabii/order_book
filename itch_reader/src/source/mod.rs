use anyhow::Result;

use crate::{
    book::BookManager,
    source::{file::FileReplay, udp::UdpStreamReplay},
};

pub mod file;
pub mod framing;
pub mod udp;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stats {
    /// Total MoldUDP64 packets received (0 when running in file-replay mode).
    pub packets: u64,

    /// Count of decoded messages indexed by their raw ITCH ASCII type byte
    /// example `messages_by_type[b'A' as usize]`.
    pub messages_by_type: [u64; 256],

    /// Number of times an incoming packet's sequence number jumped ahead of expected.
    pub gaps: u64,

    /// Total messages missed across all gaps (including any missed if the reader started late).
    pub lost_messages: u64,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            packets: 0,
            gaps: 0,
            lost_messages: 0,
            messages_by_type: [0; 256],
        }
    }
}

pub trait RunOrderBook {
    /// `source` could either be "127.0.0.1:8080" or "/file/location"
    fn run(&mut self, source: String, book_manager: &mut BookManager) -> Result<Stats>;
}

pub fn get_runner(source: &str) -> Box<dyn RunOrderBook> {
    if source.contains(':') {
        Box::new(UdpStreamReplay)
    } else {
        Box::new(FileReplay)
    }
}
