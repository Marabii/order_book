//! Shared helpers for the benchmarks: an ITCH 5.0 message encoder and a
//! deterministic synthetic order-flow generator.
//!
//! Every encoder returns a *framed* message (2-byte big-endian length prefix
//! followed by the message), i.e. exactly what `read_message_block` consumes.
#![allow(dead_code)]

/// Tiny deterministic PRNG (xorshift64*), so runs are reproducible without a `rand` dependency.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    #[inline]
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

fn header(buf: &mut Vec<u8>, msg_type: u8, body_len: usize, locate: u16, ts: u64) {
    let msg_len = (11 + body_len) as u16;
    buf.extend_from_slice(&msg_len.to_be_bytes());
    buf.push(msg_type);
    buf.extend_from_slice(&locate.to_be_bytes());
    buf.extend_from_slice(&0u16.to_be_bytes()); // tracking number
    buf.extend_from_slice(&ts.to_be_bytes()[2..]); // 48-bit timestamp
}

pub fn stock_name(locate: u16) -> [u8; 8] {
    let mut s = *b"        ";
    let name = format!("S{locate}");
    s[..name.len()].copy_from_slice(name.as_bytes());
    s
}

pub fn stock_directory(buf: &mut Vec<u8>, locate: u16) {
    header(buf, b'R', 28, locate, 0);
    buf.extend_from_slice(&stock_name(locate));
    buf.extend_from_slice(&[0u8; 20]);
}

pub fn add_order(buf: &mut Vec<u8>, locate: u16, oref: u64, buy: bool, shares: u32, price: u32) {
    header(buf, b'A', 25, locate, 0);
    buf.extend_from_slice(&oref.to_be_bytes());
    buf.push(if buy { b'B' } else { b'S' });
    buf.extend_from_slice(&shares.to_be_bytes());
    buf.extend_from_slice(&stock_name(locate));
    buf.extend_from_slice(&price.to_be_bytes());
}

pub fn add_order_mpid(
    buf: &mut Vec<u8>,
    locate: u16,
    oref: u64,
    buy: bool,
    shares: u32,
    price: u32,
) {
    header(buf, b'F', 29, locate, 0);
    buf.extend_from_slice(&oref.to_be_bytes());
    buf.push(if buy { b'B' } else { b'S' });
    buf.extend_from_slice(&shares.to_be_bytes());
    buf.extend_from_slice(&stock_name(locate));
    buf.extend_from_slice(&price.to_be_bytes());
    buf.extend_from_slice(b"MPID");
}

pub fn order_executed(buf: &mut Vec<u8>, locate: u16, oref: u64, shares: u32) {
    header(buf, b'E', 20, locate, 0);
    buf.extend_from_slice(&oref.to_be_bytes());
    buf.extend_from_slice(&shares.to_be_bytes());
    buf.extend_from_slice(&0u64.to_be_bytes()); // match number
}

pub fn order_executed_with_price(buf: &mut Vec<u8>, locate: u16, oref: u64, shares: u32, price: u32) {
    header(buf, b'C', 25, locate, 0);
    buf.extend_from_slice(&oref.to_be_bytes());
    buf.extend_from_slice(&shares.to_be_bytes());
    buf.extend_from_slice(&0u64.to_be_bytes()); // match number
    buf.push(b'Y');
    buf.extend_from_slice(&price.to_be_bytes());
}

pub fn order_cancel(buf: &mut Vec<u8>, locate: u16, oref: u64, shares: u32) {
    header(buf, b'X', 12, locate, 0);
    buf.extend_from_slice(&oref.to_be_bytes());
    buf.extend_from_slice(&shares.to_be_bytes());
}

pub fn order_delete(buf: &mut Vec<u8>, locate: u16, oref: u64) {
    header(buf, b'D', 8, locate, 0);
    buf.extend_from_slice(&oref.to_be_bytes());
}

pub fn order_replace(buf: &mut Vec<u8>, locate: u16, old: u64, new: u64, shares: u32, price: u32) {
    header(buf, b'U', 24, locate, 0);
    buf.extend_from_slice(&old.to_be_bytes());
    buf.extend_from_slice(&new.to_be_bytes());
    buf.extend_from_slice(&shares.to_be_bytes());
    buf.extend_from_slice(&price.to_be_bytes());
}

/// A non-book message (System Event 'S') that the decoder maps to `ItchMessage::Other`.
pub fn system_event(buf: &mut Vec<u8>) {
    header(buf, b'S', 1, 0, 0);
    buf.push(b'O');
}

struct Live {
    oref: u64,
    locate: u16,
    shares: u32,
    price: u32,
}

/// Generates a valid, self-consistent framed ITCH stream: stock directory
/// messages first, then `n_messages` order events whose mix roughly follows a
/// real NASDAQ day (adds and deletes dominate, then replaces, executions, cancels).
///
/// Until `target_live` resting orders exist, only adds are generated, so the
/// book quickly reaches a realistic size (a BX day peaks around 50-70k).
///
/// Every reference to an order is to one that is still live, so the stream can
/// be applied to a fresh `BookManager` without errors.
pub fn synthetic_stream(n_stocks: u16, n_messages: usize, target_live: usize, seed: u64) -> Vec<u8> {
    let mut rng = Rng::new(seed);
    let mut buf = Vec::with_capacity(n_messages * 36);
    let mut live: Vec<Live> = Vec::new();
    let mut next_ref: u64 = 1;

    for locate in 1..=n_stocks {
        stock_directory(&mut buf, locate);
    }

    // Prices cluster around a per-stock mid so levels get reused, like a real book.
    let mid = |locate: u16| 100_000 + (locate as u32) * 1_000;

    for _ in 0..n_messages {
        let roll = rng.below(100);
        // Build the book up (and keep it from draining): add while below target.
        let action = if live.len() < target_live.max(1) { 0 } else { roll };

        match action {
            // ~44% adds (A and a few F)
            0..=43 => {
                let locate = 1 + rng.below(n_stocks as u64) as u16;
                let buy = rng.below(2) == 0;
                let offset = rng.below(200) as u32;
                let price = if buy { mid(locate) - offset } else { mid(locate) + offset };
                let shares = 100 * (1 + rng.below(10) as u32);
                let oref = next_ref;
                next_ref += 1;
                if roll % 10 == 0 {
                    add_order_mpid(&mut buf, locate, oref, buy, shares, price);
                } else {
                    add_order(&mut buf, locate, oref, buy, shares, price);
                }
                live.push(Live { oref, locate, shares, price });
            }
            // ~38% deletes
            44..=81 => {
                let i = rng.below(live.len() as u64) as usize;
                let o = live.swap_remove(i);
                order_delete(&mut buf, o.locate, o.oref);
            }
            // ~10% replaces
            82..=91 => {
                let i = rng.below(live.len() as u64) as usize;
                let new_ref = next_ref;
                next_ref += 1;
                let o = &mut live[i];
                let new_price = (o.price as i64 + rng.below(21) as i64 - 10).max(1) as u32;
                let new_shares = 100 * (1 + rng.below(10) as u32);
                order_replace(&mut buf, o.locate, o.oref, new_ref, new_shares, new_price);
                o.oref = new_ref;
                o.price = new_price;
                o.shares = new_shares;
            }
            // ~5% executions (E and a few C), ~3% cancels; partial or full
            _ => {
                let i = rng.below(live.len() as u64) as usize;
                let o = &mut live[i];
                let qty = if o.shares > 100 && rng.below(2) == 0 { 100 } else { o.shares };
                let (locate, oref, price) = (o.locate, o.oref, o.price);
                match roll {
                    92..=95 => order_executed(&mut buf, locate, oref, qty),
                    96 => order_executed_with_price(&mut buf, locate, oref, qty, price),
                    _ => order_cancel(&mut buf, locate, oref, qty),
                }
                o.shares -= qty;
                if o.shares == 0 {
                    live.swap_remove(i);
                }
            }
        }
    }

    buf
}
