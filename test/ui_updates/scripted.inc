// The UI fixture uses memory only. Engine oracles cover real chunking,
// board checks, second validation and boot metadata failures separately.
struct ScriptedImage {
  unsigned char slot[100]{};
  unsigned written = 0;
  explicit ScriptedImage(bool sd) {
    record(sd ? "SIM partition.next reopen validate reopen" : "SIM network.get");
    record("SIM erase");
    memset(slot, 0xff, sizeof(slot));
  }
  void advance(unsigned end) {
    assert(written <= end && end <= sizeof(slot));
    for (; written < end; ++written) slot[written] = written ^ 0x5a;
    record("SIM write %u", end);
  }
  void finish(bool ok) {
    if (!ok) return;
    assert(written == sizeof(slot));
    for (unsigned i = 0; i < written; ++i) assert(slot[i] == (i ^ 0x5a));
    record("SIM verify boot");
  }
};
