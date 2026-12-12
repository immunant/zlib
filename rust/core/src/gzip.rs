//! Gzip file mode parsing and logical positions, adapted from gzlib.c.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Read,
    Write,
    Append,
}

pub struct Options {
    pub access: Access,
    pub direct: i32,
    pub level: i32,
    pub strategy: i32,
    pub exclusive: bool,
    pub cloexec: bool,
    pub nonblocking: bool,
}

impl Options {
    pub fn parse(mode: &[u8]) -> Option<Self> {
        let mut access = None;
        let mut result = Self {
            access: Access::Read,
            direct: 0,
            level: -1,
            strategy: 0,
            exclusive: false,
            cloexec: false,
            nonblocking: false,
        };
        for &ch in mode {
            match ch {
                b'0'..=b'9' => result.level = (ch - b'0').into(),
                b'r' => access = Some(Access::Read),
                b'w' => access = Some(Access::Write),
                b'a' => access = Some(Access::Append),
                b'+' => return None,
                b'e' => result.cloexec = true,
                b'x' => result.exclusive = true,
                b'N' => result.nonblocking = true,
                b'f' => result.strategy = 1,
                b'h' => result.strategy = 2,
                b'R' => result.strategy = 3,
                b'F' => result.strategy = 4,
                b'G' => result.direct = -1,
                b'T' => result.direct = 1,
                _ => {}
            }
        }
        result.access = access?;
        match (result.access, result.direct) {
            (Access::Read, 1) | (Access::Write | Access::Append, -1) => None,
            (Access::Read, 0) => {
                result.direct = 1;
                Some(result)
            }
            _ => Some(result),
        }
    }
}

/// Logical read position and remaining buffered range.
pub struct Buffered {
    pub available: u32,
    pub position: i64,
}

impl Buffered {
    pub fn take(&mut self, requested: u32) -> u32 {
        let count = self.available.min(requested);
        self.available -= count;
        self.position = self.position.wrapping_add(count.into());
        count
    }
}

#[cfg(test)]
mod tests;
