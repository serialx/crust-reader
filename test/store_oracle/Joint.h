// Included in the live host driver only. The load calls and Home reads
// come from setup and the two resource callbacks in the disposable tree.
template <class Load>
void step(int i, int refused, Load load) {
  ordered::emit(ordered::Start, i);
  cssTestFailAllocation(i == refused ? 0 : SIZE_MAX);
  const bool ok = load();
  ordered::emit(ordered::Done, i, ok);
  cssTestFailAllocation(SIZE_MAX);
}
#include "Joint.inc"

void joint(std::istringstream& input, const string& servers, const string& tokens, const string& hashes) {
  int refused;
  if (!(input >> refused)) std::exit(2);
  card::files["/.crosspoint/opds.json"] = unhex(servers);
  card::files["/.crosspoint/opds_tokens.json"] = unhex(tokens);
  card::files["/.crosspoint/lcp_passphrases.json"] = unhex(hashes);
  card::meter = true;
  ordered::begin();
  home();
  boot(refused);
  home();
  boot(-1);
  home();
  report("boot");
}

string_view blocked() {
  home();
  cssTestFailAllocation(1);
  auto status = oracle_probe(StoreProbe::VisitServers);
  cssTestFailAllocation(SIZE_MAX);
  if (status != 2) std::_Exit(7);
  home();
  // Mutate before the rejected write so Home sees a nonempty live list.
  // Pause the writer after it takes the mutex and read from another task.
  ordered::inside = [] {
    card::Pause pause;
    std::thread reader(home);
    reader.join();
  };
  const bool saved = execute("browser-put") == "1";
  ordered::inside = nullptr;
  home();
  if (saved || oracle_probe(StoreProbe::VisitServers) != 1) std::_Exit(8);
  home();
  return result(persist(false));
}
