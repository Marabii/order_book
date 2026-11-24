use std::{
    fmt::Display,
    ops::{Add, AddAssign},
};

use arbitrary_int::u48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StockLocate(pub u16);
impl StockLocate {
    pub fn index(&self) -> usize {
        self.0 as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OrderRef(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchNumber(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Price(pub u32);
impl Display for Price {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:.4}", self.0 as f64 / 100.0) // ITCH 5.0 encodes prices with 4 implied decimal places.
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shares(pub u32);

impl Add for Shares {
    type Output = Shares;

    fn add(self, rhs: Self) -> Self::Output {
        Shares(self.0 + rhs.0)
    }
}

impl AddAssign for Shares {
    fn add_assign(&mut self, rhs: Self) {
        self.0 += rhs.0
    }
}

impl Shares {
    #[inline]
    pub fn checked_sub(self, rhs: Shares) -> Option<Shares> {
        self.0.checked_sub(rhs.0).map(Shares)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timestamp(pub u48);

impl Display for Timestamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        const NANOS_PER_SEC: u64 = 1_000_000_000;
        const SECS_PER_MIN: u64 = 60;
        const SECS_PER_HOUR: u64 = 3_600;

        let raw_nanos = self.0.value();
        let total_secs = raw_nanos / NANOS_PER_SEC;
        let nanos = raw_nanos % NANOS_PER_SEC;

        let hours = total_secs / SECS_PER_HOUR;
        let minutes = (total_secs % SECS_PER_HOUR) / SECS_PER_MIN;
        let seconds = total_secs % SECS_PER_MIN;

        write!(f, "{hours:02}:{minutes:02}:{seconds:02}.{nanos:09}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stock(pub [u8; 8]);

impl Display for Stock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let end = self
            .0
            .iter()
            .rposition(|&b| b != b' ')
            .map_or(0, |idx| idx + 1);

        let s = std::str::from_utf8(&self.0[..end]).map_err(|_| std::fmt::Error)?;
        f.write_str(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mpid(pub [u8; 4]);
