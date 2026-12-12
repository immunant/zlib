//! Bounded stream calls for size_t-sized input and output.
use crate::stream::*;

pub struct Outcome {
    pub status: i32,
    pub read: usize,
    pub written: usize,
}

impl Codec {
    pub fn compress(level: i32) -> Self {
        Self::Encode {
            level,
            bits: 15,
            strategy: 0,
        }
    }
    pub fn uncompress() -> Self {
        Self::Decode { bits: 15 }
    }

    pub fn run(
        self,
        session: &mut impl Session<usize>,
        len: usize,
        capacity: usize,
    ) -> Result<Outcome, i32> {
        let status = session.start(self);
        if status != OK {
            return Err(status);
        }
        let mode = self.direction();
        let encoding = mode == Direction::Write;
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
            let status = session.step(
                mode,
                len - input - available.input as usize,
                capacity - output - available.output as usize,
                &mut available,
                flush,
            );
            if status != OK {
                break status;
            }
        };
        input += available.input as usize;
        output += available.output as usize;
        session.end(mode);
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
