use anyhow::Result;
use chrono::Utc;
use memmap2::Mmap;
use std::{
    fs::File,
    time::{Duration, Instant},
};

const ITCH_FILE_LOCATION: &str = "../ITCH/01302019.NASDAQ_ITCH50";
const PACKET_SIZE: usize = 1400;

struct MoldUDP64 {
    session: [u8; 10],
    sequence_number: u64,
    message_count: u16,
}

struct Message<'a> {
    mold_udp_header: MoldUDP64,
    data: &'a [u8],
}

fn main() -> Result<()> {
    let session = generate_session();
    let file = File::open(ITCH_FILE_LOCATION)?;
    let mmap = unsafe { Mmap::map(&file)? };
    let raw_binary = &mmap[..];

    // Initialize Connection:
    let mut conn = crate::conn::Connection::new("127.0.0.1:8080", "127.0.0.1:8081")?;

    let mut message_count: u16 = 0;
    let mut sequence_number: u64 = 0;

    // sliding window
    let mut i: usize = 0;
    let mut j: usize = 0;

    // Track number of packets sent per second:
    let mut start = Instant::now();
    let mut number_of_packets_sec: u64 = 0;

    while j < raw_binary.len() {
        let length = match read_length_and_jump(j, raw_binary) {
            Some(v) => v,
            None => {
                break;
            }
        };

        if j + 2 + length + 20 - i > PACKET_SIZE {
            // Send over the current packet.
            let header = MoldUDP64 {
                session,
                sequence_number,
                message_count,
            };

            let msg = Message {
                mold_udp_header: header,
                data: &raw_binary[i..j],
            };

            conn.send_data(msg)?;

            if start.elapsed() > Duration::from_secs(1) {
                println!(
                    "Number of packets sent per second: {}",
                    number_of_packets_sec
                );
                number_of_packets_sec = 0;
                start = Instant::now();
            }

            number_of_packets_sec += 1;
            sequence_number += 1;
            message_count = 0;
            i = j;
        }

        message_count += 1;
        j += 2 + length;
    }

    // handle the last packet:
    if j > i {
        let header = MoldUDP64 {
            session,
            sequence_number,
            message_count,
        };

        let msg = Message {
            mold_udp_header: header,
            data: &raw_binary[i..j],
        };

        conn.send_data(msg)?;
    }

    Ok(())
}

fn generate_session() -> [u8; 10] {
    let utc_now = Utc::now();
    let utc_date = utc_now.date_naive();
    let formatted_date = utc_date.format("%Y-%m-%d").to_string();

    formatted_date.as_bytes().try_into().unwrap()
}

fn read_length_and_jump(j: usize, raw_binary: &[u8]) -> Option<usize> {
    let slice = raw_binary.get(j..j + 2)?;

    let array: [u8; 2] = slice.try_into().ok()?;

    let length_u16 = u16::from_be_bytes(array);

    let length_usize = length_u16 as usize;

    Some(length_usize)
}

mod conn {
    use crate::{Message, PACKET_SIZE};
    use anyhow::Result;
    use std::net::UdpSocket;

    pub struct Connection {
        dest1: &'static str, // 127.0.0.1:8080
        dest2: &'static str, // 127.0.0.1:8081
        socket: UdpSocket,
        packet: [u8; PACKET_SIZE],
    }

    impl Connection {
        pub fn new(dest1: &'static str, dest2: &'static str) -> Result<Self> {
            Ok(Self {
                dest1,
                dest2,
                socket: UdpSocket::bind("0.0.0.0:0")?,
                packet: [0; PACKET_SIZE],
            })
        }

        pub fn send_data(&mut self, msg: Message) -> Result<()> {
            self.convert_to_bytearr(msg);

            self.socket.send_to(&self.packet, self.dest1)?;
            self.socket.send_to(&self.packet, self.dest2)?;

            Ok(())
        }

        fn convert_to_bytearr(&mut self, msg: Message) {
            self.packet = [0; PACKET_SIZE]; // Zero out the existing bytes.

            self.packet[0..10].copy_from_slice(&msg.mold_udp_header.session);
            self.packet[10..18].copy_from_slice(&msg.mold_udp_header.sequence_number.to_be_bytes());
            self.packet[18..20].copy_from_slice(&msg.mold_udp_header.message_count.to_be_bytes());
            self.packet[20..msg.data.len() + 20].copy_from_slice(msg.data);
        }
    }
}
