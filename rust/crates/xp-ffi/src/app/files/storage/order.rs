#![forbid(unsafe_code)]
//! Keep the index permutation of the J5A GNU sort, including numeric ties.
//! Files and the picture viewer both use this order to select the next row.
use super::{Name, Names, Storage};
use core::ffi::CStr;

#[inline(always)]
fn at<'a>(names: &Names<'a>, rows: &[Name], i: usize) -> Option<&'a CStr> {
    names.get(*rows.get(i)?)
}

#[inline(never)]
fn before(io: &impl Storage, a: Option<&CStr>, b: Option<&CStr>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return false;
    };
    match (a.to_bytes(), b.to_bytes()) {
        ([.., b'/'], [.., b'/']) => io.less(a, b),
        ([.., b'/'], _) => true,
        (_, [.., b'/']) => false,
        _ => io.less(a, b),
    }
}

// Descend before comparing with the displaced value. The right child wins ties.
fn adjust(io: &impl Storage, names: &Names<'_>, rows: &mut [Name], top: usize) {
    let mut hole = top;
    while hole < rows.len() / 2 {
        let left = 2 * hole + 1;
        let right = left + 1;
        let child =
            if right < rows.len() && !before(io, at(names, rows, right), at(names, rows, left)) {
                right
            } else {
                left
            };
        rows.swap(hole, child);
        hole = child;
    }
    while hole > top {
        let parent = (hole - 1) / 2;
        if !before(io, at(names, rows, parent), at(names, rows, hole)) {
            break;
        }
        rows.swap(parent, hole);
        hole = parent;
    }
}

const INSERTION_LIMIT: usize = 16;

// A C3 index Vec fits at most (2^31 - 1) / 4 entries. A split needs
// at least 17 entries. Following the smaller half at every split allows
// 1 + floor(log2(floor(536870911 / 17))) = 25 simultaneous deferred halves.
const CAPACITY: usize = 25;

#[derive(Clone, Copy, Default)]
struct Span {
    start: usize,
    end: usize,
    depth: usize,
}

#[derive(Default)]
struct Pending {
    spans: [Span; CAPACITY],
    used: usize,
}

impl Pending {
    fn split(&mut self, span: Span, cut: usize) -> Option<Span> {
        let mid = span.start + cut;
        let depth = span.depth - 1;
        let left = Span {
            start: span.start,
            end: mid,
            depth,
        };
        let right = Span {
            start: mid,
            end: span.end,
            depth,
        };
        let (small, large) = if cut < span.end - mid {
            (left, right)
        } else {
            (right, left)
        };
        *self.spans.get_mut(self.used)? = large;
        self.used += 1;
        Some(small)
    }

    fn pop(&mut self) -> Option<Span> {
        self.used = self.used.checked_sub(1)?;
        self.spans.get(self.used).copied()
    }
}

fn partition(io: &impl Storage, names: &Names<'_>, rows: &mut [Name]) -> usize {
    // Break ties toward the middle entry when all three compare equal.
    let candidate = |i| (i, at(names, rows, i));
    let first = candidate(1);
    let middle = candidate(rows.len() / 2);
    let c = candidate(rows.len() - 1);
    let (a, b) = if before(io, first.1, middle.1) {
        (first, middle)
    } else {
        (middle, first)
    };
    let (median, pivot) = if before(io, b.1, c.1) {
        b
    } else if before(io, a.1, c.1) {
        c
    } else {
        a
    };
    rows.swap(0, median);
    let (mut left, mut right) = (1, rows.len());
    loop {
        while before(io, at(names, rows, left), pivot) {
            left += 1;
        }
        right -= 1;
        while before(io, pivot, at(names, rows, right)) {
            right -= 1;
        }
        if left >= right {
            break;
        }
        rows.swap(left, right);
        left += 1;
    }
    left
}

fn runs(io: &impl Storage, names: &Names<'_>, rows: &mut [Name]) -> Option<()> {
    let mut pending = Pending::default();
    let mut span = Span {
        start: 0,
        end: rows.len(),
        depth: 0,
    };
    let mut n = rows.len();
    while n > 1 {
        n >>= 1;
        span.depth += 2;
    }
    loop {
        let run = rows.get_mut(span.start..span.end)?;
        if run.len() > INSERTION_LIMIT {
            if span.depth != 0 {
                span = pending.split(span, partition(io, names, run))?;
                continue;
            }
            // The depth limit belongs to this range, not the whole array.
            for top in (0..run.len() / 2).rev() {
                adjust(io, names, run, top);
            }
            for end in (1..run.len()).rev() {
                run.swap(0, end);
                adjust(io, names, &mut run[..end], 0);
            }
        }
        let Some(next) = pending.pop() else {
            return Some(());
        };
        span = next;
    }
}

pub(super) fn sort(io: &impl Storage, names: &Names<'_>, rows: &mut [Name]) -> Option<()> {
    if rows.len() > INSERTION_LIMIT {
        runs(io, names, rows)?;
    }
    // Strict insertion across the final short runs leaves ties in place.
    for end in 1..rows.len() {
        let moving = rows[end];
        let name = names.get(moving);
        let mut j = end;
        while j > 0 && before(io, name, names.get(rows[j - 1])) {
            rows[j] = rows[j - 1];
            j -= 1;
        }
        rows[j] = moving;
    }
    Some(())
}
