//! Live intermediate byte budget tracking with scope-based temporary refunds.

use std::cell::Cell;
use std::mem::size_of;

use pbi_engine::{Value, ValueKey};

use super::error::{DaxError, Result};
use super::table::{VColumn, VRow};

/// Live intermediate byte budget for a single DAX evaluation.
#[derive(Debug, Default)]
pub(crate) struct MemoryBudget {
    limit: Option<usize>,
    used: Cell<usize>,
    scope_mark: Cell<usize>,
}

impl MemoryBudget {
    pub(crate) fn new(limit: Option<usize>) -> Self {
        Self {
            limit,
            used: Cell::new(0),
            scope_mark: Cell::new(0),
        }
    }

    /// Bytes that can still be charged.
    pub(crate) fn left(&self) -> usize {
        self.limit
            .map_or(usize::MAX, |limit| limit.saturating_sub(self.used.get()))
    }

    pub(crate) fn charge(&self, bytes: usize) -> Result<()> {
        if bytes == 0 {
            return Ok(());
        }
        let next = self.used.get().saturating_add(bytes);
        if let Some(limit) = self.limit
            && next > limit
        {
            return Err(DaxError::MemoryLimit { limit });
        }
        self.used.set(next);
        Ok(())
    }

    /// Retains `bytes` beyond the active scope's entry mark (for growing
    /// collections accumulated across iterator rows).
    pub(crate) fn retain(&self, bytes: usize) -> Result<()> {
        let next_mark = self.scope_mark.get().saturating_add(bytes);
        let target = self.used.get().max(next_mark);
        if let Some(limit) = self.limit
            && target > limit
        {
            return Err(DaxError::MemoryLimit { limit });
        }
        self.scope_mark.set(next_mark);
        self.used.set(target);
        Ok(())
    }

    /// Commits `bytes` above the active scope's entry mark, dropping any extra
    /// sub-allocations when this scope exits.
    pub(crate) fn set_scope_retained(&self, bytes: usize) -> Result<()> {
        let next = self.scope_mark.get().saturating_add(bytes);
        if let Some(limit) = self.limit
            && next > limit
        {
            return Err(DaxError::MemoryLimit { limit });
        }
        self.scope_mark.set(next);
        self.used.set(self.used.get().max(next));
        Ok(())
    }

    pub(crate) fn scope(&self) -> MemoryScope<'_> {
        let prev_mark = self.scope_mark.get();
        self.scope_mark.set(self.used.get());
        MemoryScope {
            budget: self,
            prev_mark,
        }
    }
}

/// Restores `used` back to the active scope's retained mark on drop.
pub(crate) struct MemoryScope<'a> {
    budget: &'a MemoryBudget,
    prev_mark: usize,
}

impl Drop for MemoryScope<'_> {
    fn drop(&mut self) {
        self.budget.used.set(self.budget.scope_mark.get());
        self.budget.scope_mark.set(self.prev_mark);
    }
}

pub(crate) fn value_heap_bytes(v: &Value) -> usize {
    match v {
        Value::String(s) => s.len(),
        _ => 0,
    }
}

/// Heap bytes of a key's text.
pub(crate) fn key_heap_bytes(k: &ValueKey) -> usize {
    match k {
        ValueKey::Text(s) => s.len(),
        _ => 0,
    }
}

pub(crate) fn estimate_row_bytes(cols: usize, sample: &[Value]) -> usize {
    let str_bytes: usize = sample.iter().map(value_heap_bytes).sum();
    size_of::<VRow>()
        .saturating_add(cols.saturating_mul(size_of::<Value>()))
        .saturating_add(str_bytes)
        .saturating_add(size_of::<VColumn>() / 8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_refunds_temporaries_and_retains_kept_bytes() {
        let budget = MemoryBudget::new(Some(1_000));
        {
            let _outer = budget.scope();
            for _ in 0..10 {
                let _row = budget.scope();
                budget.charge(600).unwrap();
            }
            budget.charge(400).unwrap();
            budget.set_scope_retained(300).unwrap();
        }
        assert_eq!(budget.used.get(), 300);
        assert!(matches!(
            budget.charge(800),
            Err(DaxError::MemoryLimit { limit: 1_000 })
        ));
    }
}
