//! The text a whole document may expand to.

use crate::Error;

/// Counts the bytes the reader makes from a document.
///
/// They can be far more than the document has: a short name stands for a
/// long namespace, every property of an element repeats its subject and
/// value, and every copy of a pattern repeats its statements.
#[derive(Debug)]
pub(crate) struct Expansion {
    made: u64,
    /// The most bytes the input read so far may expand to.
    allowance: u64,
}

impl Expansion {
    /// A document may expand to this many times the input read so far.
    const FACTOR: u64 = 256;
    /// Less expansion than this is never refused.
    const FREE: u64 = 16 * 1024 * 1024;

    /// Reading a byte of markup again takes as long as copying this many.
    pub(crate) const READ_AGAIN: usize = 8;

    /// Record that the document was read up to `bytes`.
    pub(crate) const fn read_to(&mut self, bytes: u64) {
        let allowance = bytes.saturating_mul(Self::FACTOR);
        if allowance > self.allowance {
            self.allowance = allowance;
        }
    }

    /// Count `bytes` that are made, copied or compared for one step.
    pub(crate) const fn charge(&mut self, bytes: usize) -> Result<(), Error> {
        self.made = self.made.saturating_add(bytes as u64);
        if self.made > self.allowance {
            return Err(Error::ExpansionLimit {
                limit: self.allowance,
            });
        }
        Ok(())
    }
}

impl Default for Expansion {
    fn default() -> Self {
        Self {
            made: 0,
            allowance: Self::FREE,
        }
    }
}
