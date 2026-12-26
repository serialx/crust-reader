#![forbid(unsafe_code)]
/// Stable insertion sort. Everything the shaper sorts is short (a syllable, a cluster's marks,
/// a plan's features or one stage's lookups), and the sorts of `core` cost far more code.
pub fn stable_sort<T>(items: &mut [T], less: impl Fn(&T, &T) -> bool) {
    for end in 2..=items.len() {
        let Some(mut run) = items.get_mut(..end) else {
            return;
        };
        while let Some((value, before)) = run.split_last_mut() {
            match before.last_mut() {
                Some(previous) if less(value, previous) => core::mem::swap(value, previous),
                _ => break,
            }
            run = before;
        }
    }
}
