#![forbid(unsafe_code)]
//! A portrait X3 page lends five full blocks to the PNG decoder.
//! All data here belongs to a single failed page attempt. On refusal the
//! caller drops the page without ever publishing it to the panel.
use super::Vec;

pub type Blocks = [Vec<u8>; 13];
const BLOCK: usize = 62 * 132;
const SLOT: usize = BLOCK / 2;
const ACTIVE: usize = 6;
const WINDOW: usize = 8;

// Each pair of blocks shares one block. Unused pairs have zero length.
// A run may cross a row but never crosses the block boundary.
fn pack(b: &mut Blocks, index: usize, from: usize) -> Option<()> {
    let mut n = 0;
    let base = index % 2 * SLOT;
    let dst = index / 2;
    let mut pos = 0;
    while pos < BLOCK {
        let rest = b.get(from)?.get(pos..)?;
        let value = *rest.first()?;
        let count = rest.iter().take(255).take_while(|&&v| v == value).count();
        pos += count;
        // The reverse pass will read each pair before overwriting it.
        if n == SLOT || (index == 0 && n + 2 > pos) {
            return None;
        }
        #[cfg(not(target_os = "none"))]
        assert!(from != dst || base + n + 2 <= pos);
        let [len, byte] = b.get_mut(dst)?.get_mut(base + n..base + n + 2)? else {
            return None;
        };
        *len = count as u8;
        *byte = value;
        n += 2;
    }
    b.get_mut(dst)?.get_mut(base + n..base + SLOT)?.fill(0);
    Some(())
}

fn expand(b: &mut Blocks, index: usize, into: usize, offset: usize) -> Option<()> {
    let base = index % 2 * SLOT;
    let mut pos = offset + BLOCK;
    let mut end = base + SLOT;
    while end != base {
        end -= 2;
        let &[count, value] = b.get(index / 2)?.get(end..end + 2)? else {
            return None;
        };
        let start = pos.checked_sub(count as usize)?;
        b.get_mut(into)?.get_mut(start..pos)?.fill(value);
        pos = start;
    }
    (pos == offset).then_some(())
}

// Blocks 0 through 5 hold the twelve slots. Block 6 is the working copy.
// Release the five contiguous blocks immediately before the short tail.
pub fn begin(b: &mut Blocks) -> Option<()> {
    for i in 0..12 {
        pack(b, i, i)?;
    }
    for block in &mut b[ACTIVE + 1..12] {
        *block = Vec::new();
    }
    Some(())
}

// Index 12 is the original, shorter tail. It is never compressed.
pub fn select(b: &mut Blocks, current: &mut usize, index: usize) -> Option<usize> {
    if index != *current {
        if *current < 12 {
            pack(b, *current, ACTIVE)?;
        }
        if index < 12 {
            expand(b, index, ACTIVE, 0)?;
        }
        *current = index;
    }
    Some(if index < 12 { ACTIVE } else { 12 })
}

pub fn finish(
    b: &mut Blocks,
    current: &mut usize,
    mut window: Vec<u8>,
    scratch: &mut impl super::Scratch,
) -> Option<()> {
    select(b, current, 12)?;
    // The decoder has dropped its workspace, rows and output. The window
    // covers four blocks. Restore the fifth before publishing the page.
    b[ACTIVE + 1] = super::super::zeroed(scratch, BLOCK).ok()?;
    window.truncate(4 * BLOCK);
    b[WINDOW] = window;
    for i in (0..12).rev() {
        expand(b, i, i.min(WINDOW), i.saturating_sub(WINDOW) * BLOCK)?;
    }
    // The caller truncates the empty descriptors after moving the tail.
    b.swap(9, 12);
    Some(())
}
