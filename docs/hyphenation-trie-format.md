# Flash hyphenation tables

The eleven files under `rust/crates/xp-layout/data/hyph/` encode the same
byte transitions and Liang scores as the corresponding
[Hypher tries](https://github.com/typst/hypher/tree/main/tries).
A generator merges identical subtrees. A leaf or subtree with several
parents needs only one record. The reader follows positions in flash and
uses fixed-size word buffers. There is no decompression pass or heap buffer.

## Header and streams

The first 28 bytes are seven little-endian u32 file offsets, in this order.

| Offset field | Stream |
| --- | --- |
| 0 | Four canonical code descriptions, starting at byte 32 |
| 4 | Transition labels in code order, one UTF-8 byte each |
| 8 | Child counts in code order, one byte each |
| 12 | Shared child bit positions in code order |
| 16 | Score string offsets in code order, little-endian u16 |
| 20 | Score strings, each preceded by its byte length |
| 24 | Node bit stream, with the root at bit zero |

Byte 28 gives the bit width of an absolute node position (1 through 25).
Byte 29 gives the number of labels. The last two header bytes are zero.
Bit streams start at the most significant bit and pad the final byte with
zeros. Positions count bits from the start of the node stream. Three more
zero bytes allow four-byte lookahead at its end.

Each code description contains 16 little-endian u16 counts for lengths
0 through 15. The first count is zero. The descriptions cover labels,
shared positions, score strings and child counts in that order. The first
code of length one is zero. Add the number of codes at each length and
double to obtain the first code of the next length. The symbol index is
the number of shorter codes plus the distance from this first code.

The final four bytes hold a little-endian check value. Start with the
number of preceding bytes. For each such byte, multiply by 16,777,619
modulo 2^32 and XOR the byte. This guards against accidental damage to
the generated files. The Rust compiler checks each complete embedded
table once. A mismatch disables breaks for that language, including
fallback. At run time the reader uses checked slices and discards partial
scores on a failed read. It does not rescan flash on each word.

## Nodes

Each node begins with a score-present bit, an inline-children-present
bit and a coded child count. A node with scores then carries a coded
score string index. Each score byte is ten times a distance plus a score.
Accumulate distances in UTF-8 bytes from the pattern start and keep the
maximum score at each character boundary. The existing word rules decide
which odd scores may split a word.

A count of 255 selects an indexed node. Its bitmap has one bit per label
in code order. Each set bit has an absolute position, packed after the
bitmap in the same order. Counting set bits preceding the desired label
gives the position index.

For other nodes with inline children, five bits give the width of the
unsigned bit distance from this node to its first inline child. The
distance follows. Each transition then contains a coded label and a
shared bit. A shared transition includes a coded index into the shared
positions stream. The remaining children are consecutive records in
transition order. To reach one, skip the preceding inline siblings by
reading their headers and transition sizes. No descendant walk is needed.

The generator promotes distant siblings to shared positions. Nodes with
many children use indexed lookup. The root and nodes reached after one
label or a two-byte UTF-8 letter use a lower threshold. The defaults in
`pack` control these choices. They only affect encoding.

## Reproduction and refresh

To reproduce the English table from the pinned input, run

```sh
python3 scripts/generate_hyphenation_trie.py \
  --input test/hyphenation_eval/frozen/data/hyph/en.bin \
  --output rust/crates/xp-layout/data/hyph/en.bin
```

The compiler embeds the checked-in tables in four-byte-aligned wrappers.
Normal builds need no download. `./scripts/update_hyphenation.sh`
downloads upstream inputs and runs the packer for every language.
Changes to upstream patterns can change pagination. Review those separately
using the [frozen comparison and golden tests](../test/hyphenation_eval/README.md).
Re-encoding alone requires no change to the layout cache.

Hypher code is dual-licensed MIT/Apache-2.0. The patterns retain their
[individual licenses](https://github.com/typst/hypher/tree/main/patterns).
See the [upstream notice](https://github.com/typst/hypher#license) and
[local notices](../licenses/hyphenation.txt).
