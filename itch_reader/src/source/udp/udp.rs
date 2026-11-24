// For reading NASDAQ exchange from a UDP stream.

use anyhow::Result;
use std::net::SocketAddr;
use tokio_uring::net::UdpSocket;

use crate::{
    book::BookManager,
    protocol::Message,
    source::{RunOrderBook, Stats, framing::read_message_block, udp::moldudp64::Packet},
};

pub struct UdpStreamReplay;

const PACKET_SIZE: usize = 1400;

impl RunOrderBook for UdpStreamReplay {
    fn run(&mut self, source: String, book_manager: &mut BookManager) -> Result<Stats> {
        tokio_uring::start(async {
            let addr: SocketAddr = source.parse()?;
            let socket = UdpSocket::bind(addr).await?;
            println!("Listening on {}", addr);

            let mut buf = vec![0u8; PACKET_SIZE];

            loop {
                // It returns a tuple: (Result<(usize, SocketAddr)>, Vec<u8>)
                let (res, returned_buf) = socket.recv_from(buf).await;
                buf = returned_buf;

                match res {
                    Ok((len, _)) => {
                        let data = &mut buf[..len];
                        let mut packet = Packet::from_packet_raw(data)?;

                        for _ in 0..packet.message_count {
                            let message_block = read_message_block(&mut packet.cursor)?;
                            let message = Message::decode(message_block)?;
                            book_manager.apply(message)?;
                        }
                    }
                    Err(e) => {
                        eprintln!("UDP receive error: {}", e);
                    }
                }
            }

            #[allow(unreachable_code)]
            Ok::<Stats, anyhow::Error>(Stats::default())
        })
    }
}
