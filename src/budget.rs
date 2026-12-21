//! The caller's memory budget, and what reuse retains.

use memory_budget::reader::{MemoryBudget, MemoryBudgetError};

/// How a reader sizes its input buffer, in bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MemoryPlan {
    /// The input buffer before the source has filled it.
    first_input: usize,
    /// The size up to which reads that fill the buffer double it: the
    /// budget.
    pub(crate) max_input: usize,
}

impl MemoryPlan {
    /// The smallest budget.
    pub(crate) const MINIMUM: MemoryBudget = MemoryBudget::new(512);
    /// The input buffer of a reader without a budget of its own.
    pub(crate) const DEFAULT: MemoryBudget = MemoryBudget::new(Self::FIRST_INPUT);
    /// The division of [`Self::DEFAULT`].
    pub(crate) const DEFAULT_PLAN: Self = Self {
        first_input: Self::FIRST_INPUT,
        max_input: Self::FIRST_INPUT,
    };

    const FIRST_INPUT: usize = 8192;

    /// Divide `budget`, refused below [`Self::MINIMUM`].
    pub(crate) fn try_new(budget: MemoryBudget) -> Result<Self, MemoryBudgetError> {
        let max_input = budget.at_least(Self::MINIMUM)?.bytes();
        Ok(Self {
            first_input: max_input.min(Self::FIRST_INPUT),
            max_input,
        })
    }
}

/// The most text one scratch buffer carries to the next document.
pub(crate) const RETAINED_TEXT: usize = 8192;
/// The most entries a scratch buffer carries to the next document.
pub(crate) const RETAINED_ENTRIES: usize = 64;

/// The initialized input buffer of a reader and its planned size, which
/// doubles while reads fill it.
pub(crate) struct Window {
    // bounded: the memory budget.
    pub(crate) bytes: Vec<u8>,
    size: usize,
    max: usize,
}

impl Window {
    /// Reads into `bytes`, whose content is room, not input.
    pub(crate) fn new(plan: MemoryPlan, mut bytes: Vec<u8>) -> Self {
        bytes.truncate(plan.max_input);
        bytes.shrink_to(plan.max_input);
        Self {
            // A larger buffer left by an earlier document is used in full.
            size: plan.first_input.max(bytes.len()),
            max: plan.max_input,
            bytes,
        }
    }

    /// The buffer at its planned size, keeping its first `kept` bytes.
    pub(crate) fn sized(&mut self, kept: usize) -> &mut [u8] {
        if self.bytes.len() < self.size {
            self.bytes.truncate(kept);
            self.bytes.reserve_exact(self.size - kept);
            self.bytes.resize(self.size, 0);
        }
        &mut self.bytes
    }

    /// Record that a read filled the buffer: the source may have more.
    pub(crate) fn filled(&mut self) {
        self.size = (2 * self.size).min(self.max);
    }
}

#[cfg(test)]
mod tests {
    use super::{MemoryBudget, MemoryPlan, Window};

    #[test]
    fn a_budget_below_the_minimum_is_refused() {
        let error = MemoryPlan::try_new(MemoryBudget::new(511)).unwrap_err();
        assert_eq!(error.requested().bytes(), 511);
        assert_eq!(error.minimum(), MemoryPlan::MINIMUM);
        assert_eq!(
            MemoryPlan::try_new(MemoryPlan::DEFAULT),
            Ok(MemoryPlan::DEFAULT_PLAN)
        );
    }

    #[test]
    fn a_window_grows_to_its_budget_and_shrinks_to_a_smaller_one() {
        let plan = |bytes| MemoryPlan::try_new(MemoryBudget::new(bytes)).unwrap();
        let mut window = Window::new(plan(20_000), Vec::new());
        let mut sizes = Vec::new();
        for _ in 0..4 {
            sizes.push(window.sized(0).len());
            window.filled();
        }
        assert_eq!(sizes, [8192, 16_384, 20_000, 20_000]);
        assert_eq!(Window::new(plan(1 << 20), window.bytes).size, 20_000);
        let mut small = Window::new(plan(512), vec![1; 20_000]);
        assert_eq!(small.sized(0).len(), 512);
        assert!(small.bytes.capacity() < 1024);
    }
}
