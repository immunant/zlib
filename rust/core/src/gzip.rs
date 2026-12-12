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

/// The first three fields of gzFile_s are accessed by the public gzgetc macro.
#[derive(Default)]
#[repr(C)]
pub struct Cursor {
    pub have: u32,
    pub next: *mut u8,
    pub pos: i64,
}

impl Cursor {
    pub fn take(&mut self, n: u32) {
        self.have -= n;
        self.next = self.next.wrapping_add(n as usize);
        self.pos = self.pos.wrapping_add(n.into());
    }
}

#[cfg(test)]
mod tests;
