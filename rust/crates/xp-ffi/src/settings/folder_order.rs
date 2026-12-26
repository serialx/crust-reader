#![forbid(unsafe_code)]
//! The GNU permutation on the card. Names can tie after folding or when
//! both roots contain the same folder. Move a name and its stem together.

const LIMIT: usize = 16;
// A C3 vector of two-string entries fits at most (2^31-1)/48 rows.
// Always defer the larger half. A split needs 17 rows, so at most
// 1 + floor(log2(floor(44739242 / 17))) = 22 halves are pending.
const PENDING: usize = 22;

fn adjust(
    base: usize,
    n: usize,
    top: usize,
    less: &impl Fn(usize, usize) -> bool,
    swap: &impl Fn(usize, usize),
) {
    // The heap fallback descends to a leaf first. The right child wins ties.
    let mut hole = top;
    while hole < n / 2 {
        let left = 2 * hole + 1;
        let right = left + 1;
        let child = if right < n && !less(base + right, base + left) {
            right
        } else {
            left
        };
        swap(base + hole, base + child);
        hole = child;
    }
    while hole > top {
        let parent = (hole - 1) / 2;
        if !less(base + parent, base + hole) {
            break;
        }
        swap(base + parent, base + hole);
        hole = parent;
    }
}

fn partition(
    start: usize,
    end: usize,
    less: &impl Fn(usize, usize) -> bool,
    swap: &impl Fn(usize, usize),
) -> usize {
    // Place the median at start. The other two samples bound both scans.
    let mid = start + (end - start) / 2;
    let last = end - 1;
    let (a, b) = if less(start + 1, mid) {
        (start + 1, mid)
    } else {
        (mid, start + 1)
    };
    let median = if less(b, last) {
        b
    } else if less(a, last) {
        last
    } else {
        a
    };
    swap(start, median);
    let (mut left, mut right) = (start + 1, end);
    loop {
        while less(left, start) {
            left += 1;
        }
        right -= 1;
        while less(start, right) {
            right -= 1;
        }
        if left >= right {
            return left;
        }
        swap(left, right);
        left += 1;
    }
}

#[inline(never)]
fn runs(
    n: usize,
    less: &impl Fn(usize, usize) -> bool,
    swap: &impl Fn(usize, usize),
) -> Option<()> {
    let mut pending = [(0, 0, 0); PENDING];
    let mut used = 0;
    let (mut start, mut end, mut depth) = (0, n, 2 * n.ilog2());
    loop {
        let len = end - start;
        if len > LIMIT {
            if depth != 0 {
                depth -= 1;
                let mid = partition(start, end, less, swap);
                let slot = pending.get_mut(used)?;
                if mid - start < end - mid {
                    *slot = (mid, end, depth);
                    end = mid;
                } else {
                    *slot = (start, mid, depth);
                    start = mid;
                }
                used += 1;
                continue;
            }
            for top in (0..len / 2).rev() {
                adjust(start, len, top, less, swap);
            }
            for tail in (1..len).rev() {
                swap(start, start + tail);
                adjust(start, tail, 0, less, swap);
            }
        }
        if used == 0 {
            return Some(());
        }
        used -= 1;
        (start, end, depth) = *pending.get(used)?;
    }
}

pub(super) fn sort(
    n: usize,
    less: impl Fn(usize, usize) -> bool,
    swap: impl Fn(usize, usize),
) -> Option<()> {
    if n > LIMIT {
        runs(n, &less, &swap)?;
    }
    // Strict insertion across the final short runs preserves their tie order.
    for end in 1..n {
        let mut j = end;
        while j > 0 && less(j, j - 1) {
            swap(j, j - 1);
            j -= 1;
        }
    }
    Some(())
}
