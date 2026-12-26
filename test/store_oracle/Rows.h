// Only the live driver uses these commands. Observations never allocate from
// the store budget. Payloads stay in the same private comparison pipe as report().
extern "C" void oracle_readers(bool, void (*)(uint32_t, size_t, size_t, const uint8_t*, size_t));
extern "C" bool oracle_row_case() { return ordered::rowCase; }
extern "C" void oracle_copy(size_t index, size_t field) {
  if (ordered::rowCase) ordered::emit(ordered::Copy, index, field);
}
extern "C" void xp_test_wifi_last(XpStoreBytes);
extern "C" void xp_test_recent_update(XpStoreBytes, XpStoreBytes, XpStoreBytes, XpStoreBytes);
extern "C" void xp_test_recent_move(XpStoreBytes, XpStoreBytes, XpStoreBytes, XpStoreBytes);

string replacement;
bool privatePipe() {
  struct stat output{};
  return !fstat(STDOUT_FILENO, &output) && S_ISFIFO(output.st_mode);
}
void prepareRows(const string& next) {
  if (!ordered::stream || !privatePipe()) std::exit(2);
  ordered::rowCase = true;
  replacement = unhex(next);
  if (store == "recent") {
    card::files[KOREADER_STORE.getFilePath()] = R"({"cfgVersion":3})";
    for (int i = 0; i < 10; ++i) card::files["/b" + std::to_string(i)] = "";
  } else if (store != "wifi") {
    std::exit(2);
  }
}
string_view readRows(string_view op) {
  if (op == "replace") {
    card::Pause pause;
    card::files[path()] = replacement;
    return "ok";
  }
  if (op == "boot" && store == "recent") {
#include "RecentBoot.inc"
    return "boot";
  }
  if (op == "views") {
    oracle_readers(store == "recent", [](uint32_t kind, size_t i, size_t flag, const uint8_t* p, size_t n) {
      card::Pause pause;
      ordered::emit(ordered::View, kind, i, flag, n);
      fields.emplace_back(reinterpret_cast<const char*>(p), n);
    });
    return "ok";
  }
  if (op == "last") {
    xp_test_wifi_last(bytes(key));
  } else if (op == "move") {
    xp_test_recent_move(bytes("/b0"), bytes("/other"), bytes("/cache"), bytes("/new"));
  } else if (op == "metadata") {
    xp_test_recent_update(bytes("/b0"), bytes("changed"), bytes("author"), bytes("/new"));
  } else if (op == "prune") {
    return result(xp_recent_prune());
  } else {
    std::exit(2);
  }
  return "void";
}
