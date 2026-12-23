static std::vector<Case> directed() {
  const auto denied = [](unsigned at, unsigned length = 1) {
    return with([=](Script& s) { s.deny = at, s.denials = length; });
  };
  const auto feed = [](unsigned fault) { return with([=](Script& s) { s.feed = fault; }); };
  const Script inverted = with([](Script& s) { s.inverted = true; });
  const Script noInstall = with([](Script& s) { s.install = 1; });
  const Script shortage = with([](Script& s) { s.decode = 1, s.code = 2; });
  const Script failedSave = with([](Script& s) { s.decode = 1; });
  return {
      {"passes: gray, mono and white", {{Show}, {Open, 1}, {Open, 2}, {Open, 3}, {Leave}}},
      {"passes: inverted", {{Show, 0, inverted}, {Open, 1, inverted}, {Leave, 0, inverted}}},
      {"passes: refused source, then shown", {{Show, 0, noInstall}, {Live}, {Leave, 0, noInstall}}},
      {"passes: refused strip", {{Show, 0, denied(2)}, {Show, 0, denied(2, 3)}, {Leave, 0, denied(1, 2)}}},
      {"passes: refused first band and later band",
       {{Show, 0, with([](Script& s) { s.raster = 1; })},
        {Show, 0, with([](Script& s) { s.raster = 4; })},
        {Show, 0, with([](Script& s) { s.raster = 9; })}}},
      {"passes: wrong destination", {{Show, 0, feed(1)}, {Show, 0, feed(11)}, {Leave, 0, feed(1)}}},
      {"passes: wrong rows",
       {{Show, 0, feed(2)}, {Show, 0, feed(3)}, {Show, 0, feed(4)}, {Show, 0, feed(14)}, {Leave, 0, feed(3)}}},
      {"passes: wrong first band", {{Show, 0, feed(5)}, {Show, 0, feed(15)}, {Leave, 0, feed(5)}}},
      {"passes: short first band, and the first band read again",
       {{Show, 0, feed(6)},
        {Show, 0, feed(16)},
        {Show, 0, with([](Script& s) { s.feed = 16, s.raster = 2; })},
        {Leave, 0, feed(6)}}},
      {"passes: interrupted", {{Show, 0, feed(7)}, {Show, 0, feed(17)}, {Leave, 0, feed(7)}, {Live}}},
      {"confirmation: visitor, capture, popup",
       {{Show},
        {Save, 1, shortage},
        {Live},
        {Capture},
        {Read},
        {Drop},
        {Capture, 1},
        {Prepare},
        {Release},
        {Read},
        {Message},
        {Live}}},
      {"confirmation: popup and its progress",
       {{Show}, {Save, 0, shortage}, {Message}, {Message, 40}, {Live}, {Save, 0, shortage}, {Message, 60}}},
      {"confirmation: refused frame, plan and strip",
       {{Show},
        {Save, 1, shortage},
        {Live, 0, denied(1)},
        {Live, 0, denied(2)},
        {Live, 0, denied(3)},
        {Capture, 0, denied(1)},
        {Capture, 0, denied(2)},
        {Capture, 0, denied(3)},
        {Capture, 0, denied(4)},
        {Live}}},
      {"confirmation: shown again after a shortage, refused twice",
       {{Show},
        {Save, 1, with([](Script& s) { s.decode = 1, s.code = 2, s.install = 3; })},
        {Live},
        {Save, 1, with([](Script& s) { s.decode = 1, s.code = 2, s.frame = 2; })},
        {Live},
        {Leave},
        {Live}}},
      {"white: visitor and refused capture",
       {{Open, 1}, {Save, 2, shortage}, {Live}, {Capture}, {Capture, 1}, {Message}, {Live}}},
      {"white: popup refused, save repeated",
       {{Open, 1}, {Save, 2, with([](Script& s) { s.popup = 1; })}, {Live}, {Capture}, {Save, 2}, {Live}}},
      {"cover: converted image below the result", {{Show}, {Save, 2}, {Live}, {Capture}, {Read}}},
      {"cover: copied bitmap keeps white below", {{Open, 1}, {Save, 2}, {Live}}},
      {"cover: confirmed from the dialog", {{Show}, {Save, 0}, {Live}, {Open, 1}, {Save, 1}, {Live}}},
      {"cover: failed save", {{Show}, {Save, 2, failedSave}, {Live}, {Save, 1, failedSave}, {Live}}},
      {"cover: missing image, no memory and refused pixels",
       {{Show},
        {Save, 2, with([](Script& s) { s.decode = 2; })},
        {Save, 2, with([](Script& s) { s.decode = 2, s.code = 2; })},
        {Save, 2, with([](Script& s) { s.decode = 3; })},
        {Save, 2, with([](Script& s) { s.decode = 3, s.code = 2; })},
        {Live}}},
      {"supplied image: next image over the old one", {{Show}, {Select, 1}, {Select, 2}, {Live}}},
      {"supplied image: hints refused below the popup",
       {{Show}, {Select, 1, with([](Script& s) { s.hints = 1; })}, {Live}, {Select, 2}, {Live}}},
      {"supplied image: lost file leaves white below",
       {{Show}, {Select, 1, failedSave}, {Live}, {Select, 2, shortage}, {Live}}},
      {"supplied image: moved box refuses the progress", {{Show}, {Select, 1, feed(8)}, {Live}, {Save, 2, feed(8)}}},
      {"supplied image: each popup refused",
       {{Show},
        {Select, 1, with([](Script& s) { s.popup = 1; })},
        {Select, 1, with([](Script& s) { s.popup = 2; })},
        {Select, 1, with([](Script& s) { s.popup = 3; })},
        {Select, 1, with([](Script& s) { s.popup = 4; })},
        {Live}}},
      {"supplied image: interrupted popup is not kept",
       {{Show}, {Select, 1, feed(7)}, {Live}, {Select, 2, feed(17)}, {Live}, {Save, 2, feed(7)}, {Live}}},
      {"diagnostic: visitor, capture and popup",
       {{Show, 0, failedSave}, {Live}, {Capture}, {Read}, {Drop}, {Capture, 1}, {Release}, {Message}, {Live}}},
      {"diagnostic: refused frame, strip, plan and source",
       {{Show, 0, with([](Script& s) { s.decode = 1, s.deny = 1; })},
        {Retry},
        {Show, 0, with([](Script& s) { s.decode = 1, s.deny = 2; })},
        {Retry, 0, denied(1)},
        {Retry, 0, denied(3)},
        {Retry, 0, noInstall},
        {Live},
        {Retry},
        {Live, 0, denied(2)},
        {Capture, 0, denied(4)}}},
      {"diagnostic: inverted", {{Show, 0, with([](Script& s) { s.decode = 1, s.inverted = true; })}, {Live}}},
      {"stale: replaced file below a popup and a capture",
       {{Show}, {Live, 0, with([](Script& s) { s.rewrite = 7; })}, {Message, 0, with([](Script& s) {
                                                                      s.rewrite = 7;
                                                                    })}}},
  };
}

int main() {
  for (const auto& c : directed()) {
    std::printf("%s%s\n", c.name.c_str(), check(c, 0).c_str());
    for (int kind : {1, 2}) check(c, kind);
  }
  // Each single refusal and each wrong panel request, on every way to reach row 24.
  for (int kind = 0; kind < 3; ++kind)
    for (const auto& [op, argument] : std::initializer_list<std::pair<Op, int>>{
             {Show, 0}, {Open, 1}, {Select, 1}, {Select, 2}, {Leave, 0}, {Save, 0}, {Save, 1}, {Save, 2}, {Retry, 0}}) {
      const auto one = [&](const Script& s) {
        check({"refusal", {{Show}, {op, argument, s}, {Live}, {Capture, 1}, {Read}, {Message}, {Leave}, {Live}}}, kind);
        check({"refusal", {{Open, 3}, {Save, 1, s}, {op, argument, s}, {Live, 0, s}, {Capture, 0, s}, {Leave}}}, kind);
      };
      for (uint32_t at = 1; at < 24; ++at)
        for (uint32_t length : {1u, 2u, 99u}) one(with([=](Script& s) { s.deny = at, s.denials = length; }));
      for (uint32_t fault = 1; fault < 9; ++fault)
        for (uint32_t skipped : {0u, 10u}) one(with([=](Script& s) { s.feed = fault + skipped; }));
      for (uint32_t at = 1; at < 7; ++at) {
        for (uint32_t code : {1u, 2u}) one(with([=](Script& s) { s.decode = at, s.code = code; }));
        one(with([=](Script& s) { s.popup = at; }));
        one(with([=](Script& s) { s.install = at; }));
        one(with([=](Script& s) { s.frame = at; }));
        one(with([=](Script& s) { s.hints = at; }));
        one(with([=](Script& s) { s.raster = at; }));
      }
    }
  for (unsigned i = 0; i < 8000; ++i) {
    Case c;
    c.name = "random " + std::to_string(i);
    if (next() % 4) c.steps.push_back({Show});
    for (unsigned n = 3 + next() % 10; n; --n) {
      auto op = Op(next() % 16);
      // Row 23 covers the overlays and the detached life. Spend these on saves and siblings.
      if (op >= Release && next() % 2) op = next() % 2 ? Save : Select;
      if (op == Leave && next() % 3) continue;
      const int argument = op == Message ? int(next() % 2 * (next() % 100)) : op == Cover ? next() % 3 : next() % 4;
      c.steps.push_back({op, argument, next() % 2 ? Script{} : randomScript()});
    }
    check(c, i % 3);
  }
  std::printf("%u cases, trace %016llx\n", cases, static_cast<unsigned long long>(traceDigest));
}
