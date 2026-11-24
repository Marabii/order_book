use std::error::Error;
use std::fmt::Display;

use arbitrary_int::u48;

pub struct Cursor<'a> {
    remaining: &'a [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Truncated {
    pub needed: usize,    // how many bytes we tried to read or skip.
    pub remaining: usize, // how many bytes were actually there. This should be always smaller than needed when Truncated error is returned.
}

impl Display for Truncated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Tried to read {} bytes, but there were only {} bytes left",
            self.needed, self.remaining
        )
    }
}

impl Error for Truncated {}

impl<'a> Cursor<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { remaining: bytes }
    }

    pub fn len(&self) -> usize {
        self.remaining.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    // Skips n bytes
    #[inline]
    pub fn skip(&mut self, n: usize) -> Result<(), Truncated> {
        match self.remaining.split_at_checked(n) {
            Some((_, rest)) => {
                self.remaining = rest;
                Ok(())
            }
            None => Err(Truncated {
                needed: n,
                remaining: self.remaining.len(),
            }),
        }
    }

    // Reads n bytes and returns them skipping forward.
    #[inline]
    pub fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], Truncated> {
        match self.remaining.split_at_checked(n) {
            Some((head, rest)) => {
                self.remaining = rest;
                Ok(head)
            }
            None => Err(Truncated {
                needed: n,
                remaining: self.remaining.len(),
            }),
        }
    }

    // Reads N bytes into an array.
    #[inline]
    pub fn read_array<const N: usize>(&mut self) -> Result<[u8; N], Truncated> {
        match self.remaining.split_first_chunk::<N>() {
            Some((&chunk, rest)) => {
                self.remaining = rest;
                Ok(chunk)
            }
            None => Err(Truncated {
                needed: N,
                remaining: self.remaining.len(),
            }),
        }
    }

    // big-endian to little-endian rust integers:

    #[inline]
    pub fn read_u8(&mut self) -> Result<u8, Truncated> {
        let bytes = self.read_bytes(1)?;
        Ok(u8::from_be_bytes(bytes.try_into().unwrap()))
    }

    #[inline]
    pub fn read_u16(&mut self) -> Result<u16, Truncated> {
        let bytes = self.read_bytes(2)?;
        Ok(u16::from_be_bytes(bytes.try_into().unwrap()))
    }

    #[inline]
    pub fn read_u32(&mut self) -> Result<u32, Truncated> {
        let bytes = self.read_bytes(4)?;
        Ok(u32::from_be_bytes(bytes.try_into().unwrap()))
    }

    #[inline]
    pub fn read_u64(&mut self) -> Result<u64, Truncated> {
        let bytes = self.read_bytes(8)?;
        Ok(u64::from_be_bytes(bytes.try_into().unwrap()))
    }

    #[inline]
    pub fn read_u48(&mut self) -> Result<u48, Truncated> {
        let bytes = self.read_bytes(6)?;
        Ok(u48::from_be_bytes(bytes.try_into().unwrap()))
    }
}
