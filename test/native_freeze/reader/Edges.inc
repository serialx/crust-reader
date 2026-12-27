// The frozen widget reports the four logical probes with its own button
// ordinals. Translate INPUT2's names to the same ordinals at probe time.
extern "C" void trace_edge(uint8_t key, uint8_t kind, uint8_t home) {
  assert(key == 10 || key == 9 || key == 1 || key == 0);
  printf("%s %d %d\n", kind ? "up" : "down", key == 10 ? 0 : key == 9 ? 1 : key == 1 ? 2 : 3, home);
}
extern "C" bool trace_gpio(uint8_t slot, uint8_t kind) {
  if (slot > 3) return false;
  constexpr uint8_t masks[] = {8, 4, 1, 2};
  return kind == (slot < 2) && (mapped->buttons & masks[slot]);
}
extern "C" uint8_t trace_buttons(uint8_t);
extern "C" void trace_file_labels(const char**);
static void fileLabels(const char** labels) {
  printf("map %s %s %s %s\n", labels[0], labels[1], labels[2], labels[3]);
  trace_file_labels(labels);
  if (planted("label-order")) std::swap(labels[0], labels[1]);
}
static void inputLeaf(void* popup, uint8_t home, XpEpubPopupInput* output) {
  contactLeaf(popup, home, output);
  if (output->active && !output->consumed) contactLeaf(popup, 0x80 | trace_buttons(home), output);
}
