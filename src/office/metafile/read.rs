//! Little-endian numbers of a record. `None` past its end.

use super::geometry::Point;

/// Points in one list. Each one takes much more memory than in the file.
pub const MAX_LIST: usize = 1_000_000;

#[derive(Clone, Copy)]
pub struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data }
    }

    /// Reader that starts further in the data.
    pub fn at(data: &'a [u8], offset: usize) -> Option<Self> {
        data.get(offset..).map(Self::new)
    }

    pub fn rest(&self) -> &'a [u8] {
        self.data
    }

    pub fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.data.split_at_checked(len)?;
        self.data = rest;
        Some(taken)
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn i16(&mut self) -> Option<i16> {
        self.u16().map(|v| v as i16)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn i32(&mut self) -> Option<i32> {
        self.u32().map(|v| v as i32)
    }

    pub fn size(&mut self) -> Option<usize> {
        self.u32().map(|v| v as usize)
    }

    /// 16-bit integer, as a coordinate.
    pub fn short(&mut self) -> Option<f64> {
        self.i16().map(f64::from)
    }

    /// 32-bit integer, as a coordinate.
    pub fn long(&mut self) -> Option<f64> {
        self.i32().map(f64::from)
    }

    /// 32-bit real number. Infinite and undefined values are refused.
    pub fn float(&mut self) -> Option<f64> {
        let value = f32::from_bits(self.u32()?);
        value.is_finite().then_some(f64::from(value))
    }

    pub fn floats<const N: usize>(&mut self) -> Option<[f64; N]> {
        let mut values = [0.0; N];
        for value in &mut values {
            *value = self.float()?;
        }
        Some(values)
    }

    pub fn longs<const N: usize>(&mut self) -> Option<[f64; N]> {
        let mut values = [0.0; N];
        for value in &mut values {
            *value = self.long()?;
        }
        Some(values)
    }

    pub fn shorts<const N: usize>(&mut self) -> Option<[f64; N]> {
        let mut values = [0.0; N];
        for value in &mut values {
            *value = self.short()?;
        }
        Some(values)
    }

    /// `count` items of `size` bytes. The data must hold all of them, so that a
    /// false count never reserves memory.
    pub fn items(&mut self, count: usize, size: usize) -> Option<&'a [u8]> {
        self.take(count.checked_mul(size)?)
    }

    pub fn points(&mut self, count: usize, short: bool) -> Option<Vec<Point>> {
        if count > MAX_LIST {
            return None;
        }
        let mut points = Self::new(self.items(count, if short { 4 } else { 8 })?);
        let one = |r: &mut Self| {
            Some(if short {
                (r.short()?, r.short()?)
            } else {
                (r.long()?, r.long()?)
            })
        };
        (0..count).map(|_| one(&mut points)).collect()
    }

    pub fn float_list(&mut self, count: usize) -> Option<Vec<f64>> {
        let mut list = Self::new(self.items(count, 4)?);
        (0..count).map(|_| list.float()).collect()
    }
}

/// UTF-16 text up to its first zero.
pub fn utf16(data: &[u8]) -> String {
    let units = data
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .take_while(|&unit| unit != 0);
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}
