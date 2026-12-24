//! Worker-local admission for asynchronous GET loaders in DB-backed releases.
//! Hold a slot only over the loader future; dropping it (including cancellation)
//! returns capacity. Admission precedes QuickJS and PostgreSQL, with no replay.
use std::{cell::Cell, num::NonZeroUsize};
use tre_core::{TreCode, TreError};

pub(crate) struct LoaderSlots {
    active: Cell<usize>,
    limit: NonZeroUsize,
}

pub(crate) struct LoaderSlot<'a>(&'a LoaderSlots);

impl LoaderSlots {
    pub(crate) fn new(limit: NonZeroUsize) -> Self {
        Self { active: Cell::new(0), limit }
    }

    pub(crate) fn configured() -> Result<Self, TreError> {
        let limit = match std::env::var("TRE_MAX_PENDING_LOADERS_PER_WORKER") {
            Ok(v) => parse_limit(&v)?,
            Err(std::env::VarError::NotPresent) => NonZeroUsize::new(32).unwrap(),
            Err(std::env::VarError::NotUnicode(_)) => return Err(invalid_limit()),
        };
        Ok(Self::new(limit))
    }

    pub(crate) fn acquire(&self) -> Result<LoaderSlot<'_>, TreError> {
        let active = self.active.get();
        if active >= self.limit.get() {
            return Err(TreError::from_code(TreCode::Q0304, "Concurrent loader capacity exhausted"));
        }
        self.active.set(active + 1);
        Ok(LoaderSlot(self))
    }
}

fn invalid_limit() -> TreError {
    TreError::from_code(TreCode::Q0104, "TRE_MAX_PENDING_LOADERS_PER_WORKER must be a positive integer")
}

fn parse_limit(value: &str) -> Result<NonZeroUsize, TreError> {
    value.parse::<NonZeroUsize>().map_err(|_| invalid_limit())
}

impl Drop for LoaderSlot<'_> {
    fn drop(&mut self) {
        self.0.active.set(self.0.active.get() - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_slots_release_on_drop_and_are_independent() {
        let one = LoaderSlots::new(NonZeroUsize::new(2).unwrap());
        let other = LoaderSlots::new(NonZeroUsize::new(1).unwrap());
        let first = one.acquire().unwrap();
        let second = one.acquire().unwrap();
        let over = one.acquire().err().unwrap();
        assert_eq!(over.status, 503);
        assert_eq!(over.code, TreCode::Q0304);
        let independent = other.acquire().unwrap();
        drop(first);
        let replacement = one.acquire().unwrap();
        assert!(one.acquire().is_err());
        drop((replacement, second, independent));
        assert_eq!(one.active.get(), 0);
        assert_eq!(other.active.get(), 0);
    }

    #[test]
    fn configuration_requires_a_strictly_positive_capacity() {
        for bad in ["", "0", "-1", "1.5", "junk"] {
            assert!(parse_limit(bad).is_err(), "{bad}");
        }
        assert_eq!(parse_limit("32").unwrap().get(), 32);
    }
}
