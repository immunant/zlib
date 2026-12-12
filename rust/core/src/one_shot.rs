//! Bounded stream calls for size_t-sized input and output.
use crate::stream::*;

#[derive(Clone, Copy)]
pub enum Codec {
    Encode {
        level: i32,
        bits: i32,
        strategy: i32,
    },
    Decode {
        bits: i32,
    },
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Available {
    pub input: u32,
    pub output: u32,
}

/// The implementation owns the backing ranges and advances its own cursors.
pub trait Session {
    fn start(&mut self, codec: Codec) -> i32;
    fn step(&mut self, available: &mut Available, flush: i32) -> i32;
    fn end(&mut self);
}

pub struct Outcome {
    pub status: i32,
    pub read: usize,
    pub written: usize,
}

impl Codec {
    pub fn run(
        self,
        session: &mut impl Session,
        len: usize,
        capacity: usize,
    ) -> Result<Outcome, i32> {
        let status = session.start(self);
        if status != OK {
            return Err(status);
        }
        let encoding = matches!(self, Self::Encode { .. });
        let max = if encoding {
            u32::MAX as usize
        } else {
            (u32::MAX as usize).min(isize::MAX as usize)
        };
        let mut available = Available::default();
        let (mut input, mut output) = (len, capacity);
        let status = loop {
            if available.output == 0 {
                available.output = output.min(max) as u32;
                output -= available.output as usize;
            }
            if available.input == 0 {
                available.input = input.min(max) as u32;
                input -= available.input as usize;
            }
            let flush = if encoding && input == 0 { 4 } else { 0 };
            let status = session.step(&mut available, flush);
            if status != OK {
                break status;
            }
        };
        input += available.input as usize;
        output += available.output as usize;
        session.end();
        Ok(Outcome {
            status: match status {
                END => OK,
                NEED_DICT if !encoding => DATA_ERROR,
                BUFFER_ERROR if !encoding && input == 0 => DATA_ERROR,
                _ => status,
            },
            read: len - input,
            written: capacity - output,
        })
    }
}
