# 5. Judge image size and counters once per step

2026-12-28

During the redesign every unit reports image size, routes, slots, `unsafe`,
exports, raw fields and Clippy counts. The coordinator judges them once per
integration step. A rise expected by the task card does not hold the unit.
At each step the coordinator compares the raw local `gh_release` image with
the ceiling, and the release workflow may produce a file that differs by
a few hundred bytes (320 B larger for X3/X4 at crust.9).

**Replaces** the [flash rule](../../.agents/rules/hardware-resources.md#flash-size)
at `f42fdfbb4`, lines 39–41. It capped X3/X4 at 5,147,424 B and lowered
the cap after a smaller step. Step 57 (`f42fdfbb4`, raw `gh_release`) was
5,147,616 B, already 192 B over. The new ceiling leaves 299,344 B.
A step need not return to the old size. Each [app partition](../../partitions.csv)
is 6,553,600 B (lines 4–5).

X3/X4 may use at most 5,446,960 B, the size of the published `crosspoint-2.1.0-x3-x4.bin`
(SHA-256 `84a98c7ec30b6577f15c9fa8dd83304b46952bff47e941ff794d428dc3021cb0`).
That is 299,536 B above the raw crust.9 X3/X4 image (5,147,424 B) used
by the old rule. For each of the other nine boards, add 299,536 B to the
size of its published crust.9 file to get its ceiling.

| Board | 2.1.0-crust.9 release file | Published B | Ceiling B |
| --- | --- | ---: | ---: |
| Xteink X3 and X4 | `crust-2.1.0-crust.9-x3-x4.bin` | 5,147,744 | 5,446,960 |
| OnePage Reader | `crust-2.1.0-crust.9-onepage.bin` | 5,336,912 | 5,636,448 |
| Xteink X4 Pro | `crust-2.1.0-crust.9-x4pro.bin` | 5,279,424 | 5,578,960 |
| Onyx Picco / BOOX Tiles | `crust-2.1.0-crust.9-picco.bin` | 5,275,936 | 5,575,472 |
| Xteink X4 Classic (X4C) | `crust-2.1.0-crust.9-x4c.bin` | 5,263,968 | 5,563,504 |
| M5Stack Paper Mono | `crust-2.1.0-crust.9-papermono.bin` | 5,263,504 | 5,563,040 |
| EEGO Reader A4 | `crust-2.1.0-crust.9-eego_a4.bin` | 5,260,352 | 5,559,888 |
| MetalIO EInk4 | `crust-2.1.0-crust.9-metalio_eink4.bin` | 5,255,024 | 5,554,560 |
| Waveshare ESP32-S3-ePaper-3.97 | `crust-2.1.0-crust.9-ws397.bin` | 5,241,184 | 5,540,720 |
| Seeed Sticky | `crust-2.1.0-crust.9-sticky.bin` | 5,163,840 | 5,463,376 |

**Unchanged.** Keep static RAM, heap, stack and speed limits. Never raise heap or stack limits to fit a rewrite.

**Enforcement.** [The size tool](../../scripts/firmware_size.py) checks X3/X4.
The coordinator checks the other ceilings and counters by reading. A ceiling
is not a target. Each step reports and explains temporary growth
(duplicate code removed when the family moves) and lasting growth separately.
The coordinator returns to the maintainer at about 100 KB of lasting growth
or at the end of the pilot.

Amended 2026-12-30: the coordinator compares the default image at each step; the raw `gh_release` image is compared by CI on each push and locally at release qualification.
