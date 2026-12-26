#![forbid(unsafe_code)]
use super::{data, Codepoints};
use crate::text as predicates;

const MAX_BYTES: usize = 160;
const MAX_CHARS: usize = 70;
const WIDE: u8 = 255;

fn word(blob: &[u8], pos: usize) -> Option<u32> {
    Some(u32::from_le_bytes(blob.get(pos..pos + 4)?.try_into().ok()?))
}

// The pointer and every variable-width field fit a four-byte unaligned
// lookahead even at bit seven. Bit positions are local to each stream.
#[derive(Clone, Copy)]
struct Bits<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    #[inline]
    fn peek(&self) -> Option<u32> {
        let p = self.pos / 8;
        let bytes = self.bytes.get(p..p + 4)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?) << (self.pos % 8))
    }

    #[inline(always)]
    fn read(&mut self, width: usize) -> Option<usize> {
        if !(1..=25).contains(&width) {
            return None;
        }
        let value = self.peek()? >> (32 - width);
        self.pos += width;
        Some(value as usize)
    }

    // Canonical Huffman codes are consecutive within each length.
    #[optimize(speed)]
    fn symbol(&mut self, counts: &[u8]) -> Option<usize> {
        let bits = self.peek()?;
        let mut first = 0;
        let mut base = 0;
        #[expect(
            clippy::chunks_exact_to_as_chunks,
            reason = "as_chunks raised the instruction count for first chapter layout by 0.93%"
        )]
        for (i, pair) in counts.chunks_exact(2).enumerate().skip(1).take(15) {
            let count = u32::from(u16::from_le_bytes([pair[0], pair[1]]));
            let offset = (bits >> (32 - i)).wrapping_sub(first);
            if offset < count {
                self.pos += i;
                return Some((base + offset) as usize);
            }
            first = (first + count) << 1;
            base += count;
        }
        None
    }
}

struct Trie<'a> {
    bytes: &'a [u8],
    labels: &'a [u8],
    fans: &'a [u8],
    refs: &'a [u8],
    index: usize,
    tape: usize,
    nodes: &'a [u8],
    width: usize,
}

#[derive(Clone, Copy)]
struct Node<'a> {
    edges: Bits<'a>,
    fan: u8,
    levels: &'a [u8],
    first: usize,
}

impl<'a> Trie<'a> {
    fn open(bytes: &'a [u8]) -> Option<Self> {
        let offset = |i| {
            usize::try_from(word(bytes, i)?)
                .ok()
                .filter(|&n| n <= bytes.len())
        };
        let width = usize::from(*bytes.get(28)?);
        let labels = bytes.get(offset(4)?..offset(8)?)?;
        if labels.len() != usize::from(*bytes.get(29)?) || !(1..=25).contains(&width) {
            return None;
        }
        Some(Self {
            bytes,
            labels,
            fans: bytes.get(offset(8)?..offset(12)?)?,
            refs: bytes.get(offset(12)?..)?,
            index: offset(16)?,
            tape: offset(20)?,
            nodes: bytes.get(offset(24)?..)?,
            width,
        })
    }

    fn node(&self, pos: usize) -> Option<Node<'a>> {
        let mut edges = Bits {
            bytes: self.nodes,
            pos,
        };
        let flags = edges.read(2)?;
        let fan = *self.fans.get(edges.symbol(self.bytes.get(128..160)?)?)?;
        let levels = if flags & 2 != 0 {
            let i = self.index + 2 * edges.symbol(self.bytes.get(96..128)?)?;
            let offset = u16::from_le_bytes(self.bytes.get(i..i + 2)?.try_into().ok()?);
            let start = self.tape + usize::from(offset);
            let len = usize::from(*self.bytes.get(start)?);
            self.bytes.get(start + 1..start + 1 + len)?
        } else {
            &[]
        };
        let first = if flags & 1 != 0 {
            let width = edges.read(5)?;
            pos.checked_add(edges.read(width)?)?
        } else {
            0
        };
        Some(Node {
            edges,
            fan,
            levels,
            first,
        })
    }

    // Count the set bits before a label. With no label, count the whole
    // bitmap to skip a wide record among the inline siblings.
    fn rank(&self, mut bits: Bits<'_>, mut n: usize) -> Option<usize> {
        let mut rank = 0;
        while n > 0 {
            let width = n.min(24);
            rank += bits.read(width)?.count_ones() as usize;
            n -= width;
        }
        Some(rank)
    }

    fn edge(&self, bits: &mut Bits<'_>) -> Option<(usize, Option<usize>)> {
        let label = bits.symbol(self.bytes.get(32..64)?)?;
        let shared = if bits.read(1)? != 0 {
            Some(bits.symbol(self.bytes.get(64..96)?)?)
        } else {
            None
        };
        Some((label, shared))
    }

    fn skip(&self, pos: usize) -> Option<usize> {
        let node = self.node(pos)?;
        let mut bits = node.edges;
        if node.fan == WIDE {
            let count = self.rank(bits, self.labels.len())?;
            return Some(bits.pos + self.labels.len() + count * self.width);
        }
        for _ in 0..node.fan {
            self.edge(&mut bits)?;
        }
        Some(bits.pos)
    }

    // Zero is the root and is never a child. Reserve it for a normal miss,
    // so a failed checked read can discard all scores for the word.
    fn child(&self, node: Node<'_>, label: usize) -> Option<usize> {
        let mut bits = node.edges;
        if label >= self.labels.len() {
            return Some(0);
        }
        if node.fan == WIDE {
            bits.pos += label;
            if bits.read(1)? == 0 {
                return Some(0);
            }
            let rank = self.rank(node.edges, label)?;
            bits.pos = node.edges.pos + self.labels.len() + rank * self.width;
            return bits.read(self.width);
        }
        let mut earlier = 0;
        for _ in 0..node.fan {
            let (letter, shared) = self.edge(&mut bits)?;
            if label == letter {
                if let Some(index) = shared {
                    return Bits {
                        bytes: self.refs,
                        pos: index * self.width,
                    }
                    .read(self.width);
                }
                let mut next = node.first;
                for _ in 0..earlier {
                    next = self.skip(next)?;
                }
                return Some(next);
            }
            earlier += usize::from(shared.is_none());
        }
        Some(0)
    }

    #[optimize(speed)]
    fn apply(
        &self,
        letters: &mut [u8],
        offsets: &[u8],
        scores: &mut [u8; MAX_CHARS],
    ) -> Option<()> {
        for letter in letters.iter_mut() {
            *letter = self.labels.iter().position(|x| x == letter).unwrap_or(255) as u8;
        }
        let root = self.node(0)?;
        for &start in offsets {
            let mut node = root;
            for &letter in letters.get(usize::from(start)..)? {
                let next = self.child(node, usize::from(letter))?;
                if next == 0 {
                    break;
                }
                node = self.node(next)?;
                let mut split = usize::from(start);
                for &packed in node.levels {
                    split += usize::from(packed / 10);
                    if split >= letters.len() {
                        break;
                    }
                    if let Some(boundary) = offsets.iter().position(|&b| usize::from(b) == split) {
                        if boundary >= 2 && boundary + 2 <= offsets.len() {
                            scores[boundary] = scores[boundary].max(packed % 10);
                        }
                    }
                }
            }
        }
        Some(())
    }
}

pub(super) fn scores(cps: Codepoints<'_>, language: i32) -> [u8; MAX_CHARS] {
    let mut scores = [0; MAX_CHARS];
    let Some(blob) = data::trie(language) else {
        return scores;
    };
    let cyr = language == 3 || language == 8;
    let mut bytes = [0u8; MAX_BYTES];
    let mut offsets = [0u8; MAX_CHARS];
    let mut byte_len = 1;
    let mut chars = 1;
    bytes[0] = b'.';
    for (cp, _) in cps {
        if chars >= MAX_CHARS - 1
            || !(if cyr {
                predicates::cyrillic(cp)
            } else {
                predicates::latin(cp)
            })
        {
            return scores;
        }
        let cp = predicates::lower(cp);
        let Some(ch) = char::from_u32(cp) else {
            return scores;
        };
        let mut encoded = [0; 4];
        let encoded = ch.encode_utf8(&mut encoded).as_bytes();
        if byte_len + encoded.len() > MAX_BYTES {
            return scores;
        }
        offsets[chars] = byte_len as u8;
        chars += 1;
        bytes[byte_len..byte_len + encoded.len()].copy_from_slice(encoded);
        byte_len += encoded.len();
    }
    if chars == 1 || byte_len >= MAX_BYTES {
        return scores;
    }
    offsets[chars] = byte_len as u8;
    chars += 1;
    bytes[byte_len] = b'.';
    byte_len += 1;
    let Some(trie) = Trie::open(blob) else {
        return scores;
    };
    if trie
        .apply(&mut bytes[..byte_len], &offsets[..chars], &mut scores)
        .is_none()
    {
        return [0; MAX_CHARS];
    }
    scores
}
