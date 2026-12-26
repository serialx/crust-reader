using Reader = uint8_t (*)(uint32_t, uint8_t, uint8_t);
static Reader reader_probe;
using Sample = void (*)(uint8_t, XpUiInput*);
static Sample sample;
static bool (*consume)();
static void (*finish)();
static XpUiInput rustInputSnapshot(const MappedInputManager& m, H home) {
  XpUiInput input{};
  sample(static_cast<uint8_t>(home), &input);
  sampleInputTail(m, home, input);
  return input;
}
static void mappedSnapshot(uint8_t physical, uint8_t full, uint8_t release, uint8_t home, XpAppMappedSnapshot* out) {
  if (full) out->input = rustInputSnapshot(mapped, static_cast<H>(home));
  if (release) out->suppressed_release = consume();
  nativeSnapshot(physical, full, release, home, out);
}
#define main mapping_cases
