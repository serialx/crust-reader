# Who owns the displayed picture

Run `python3 test/replay_ownership/picture/check.py` at the repository root.
CTest runs the same check as `replay_ownership_picture` in the default lane.

- [Navigation](navigation.txt) covers both a value popup inside a list receipt and a separate popup that pins a kept list.
- [Sleep](sleep.txt) follows a direct reader page, the list that replaces it, detached sleep rows and Quick Resume.
- [Refusals](refusals.txt) rejects each allocation in order, starting at 1. Each trial resets the owner numbers. A retry can succeed. The final `ok` trial reaches no refusal.

The top source is the one a screenshot visits. The root is what a screen can borrow under a popup. The origin can survive a clear until a complete replacement. A dash means no record. A direct sleep source with a cleared owner reads `ended`. Quick Resume seeds the planes once and leaves no source.

Each numbered owner starts with one reference. `+#2=3` means a retain raised owner 2 to three references. `-#2=0` means its final release. `drop#2` records destruction. The observer checks the previous value at each atomic change, before destruction. It also checks that no hold, strip or counted Rust allocation remains.

The fixture links the [list frame](../p33/check.py), [redraw](../p34/check.py), [popup](../popup/library.py) and [renderer](../kept/check.py) in one process. It uses the shipping owner code with synthetic lists, page rows, hardware and font services. The screen names identify separate records. The actual routes and saved bitmaps are checked by the [X3 pairs](../../ui_screens/README.md#coverage).
