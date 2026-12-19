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
}

impl<T: Default> Default for TraceCache<T> {
    fn default() -> Self {
        Self {
            generation: None,
            value: T::default(),
        }
    }
}

/// A value computed on the background executor, keyed by what it derives from.
pub(super) enum Derived<K, T> {
    Idle,
    Pending,
    Ready { key: K, value: T },
}

// A derived Default would demand `K: Default, T: Default`; `Idle` needs neither.
#[allow(clippy::derivable_impls)]
impl<K, T> Default for Derived<K, T> {
    fn default() -> Self {
        Self::Idle
    }
}

impl<K: PartialEq + Clone, T> Derived<K, T> {
    /// The value when it belongs to `key`.
    pub(super) fn ready(&self, key: &K) -> Option<&T> {
        match self {
            Self::Ready { key: ready, value } if ready == key => Some(value),
            _ => None,
        }
    }

    pub(super) fn is_pending(&self) -> bool {
        matches!(self, Self::Pending)
    }

    pub(super) fn set(&mut self, key: K, value: T) {
        *self = Self::Ready { key, value };
    }
}
