//! One place for the values derived from the trace.

/// A value derived from the trace, rebuilt when the trace generation changes.
///
/// The generation is bumped by every operation that changes the trace
/// (open, merge, follow append, filter), so a stale value is never shown.
pub(super) struct TraceCache<T> {
    generation: Option<u64>,
    value: T,
}

impl<T: Default> TraceCache<T> {
    /// Returns the value for `generation`, building it once if needed.
    pub(super) fn get(&mut self, generation: u64, build: impl FnOnce() -> T) -> &T {
        if self.generation != Some(generation) {
            self.value = build();
            self.generation = Some(generation);
        }
        &self.value
    }

    /// The cached value, for tests that read it after a render.
    #[cfg(test)]
    pub(super) fn peek(&self) -> Option<&T> {
        self.generation.is_some().then_some(&self.value)
    }
}

impl<T: Default> Default for TraceCache<T> {
    fn default() -> Self {
        Self {
            generation: None,
            value: T::default(),
        }
    }
}
