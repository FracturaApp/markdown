//! Forward-scan cache that keeps repeated rule attempts linear.

pub(crate) const NOT_FOUND: usize = usize::MAX;

/// Caches "first position ≥ q where an intrinsic predicate holds".
///
/// A result found from `from` stays valid for every later query in
/// `from..=found`, which is how scan positions move within one range, so an
/// unclosed delimiter never makes later attempts rescan the rest of the text.
#[derive(Clone, Copy, Default)]
pub(crate) struct Forward {
	from: usize,
	found: usize,
	valid: bool,
}

impl Forward {
	#[inline]
	pub(crate) fn get(&mut self, query: usize, compute: impl FnOnce(usize) -> usize) -> usize {
		if self.valid && self.from <= query && query <= self.found {
			return self.found;
		}

		let found = compute(query);

		*self = Forward { from: query, found, valid: true };
		found
	}
}
