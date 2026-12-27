// readFileToString's context, kept until the transfer is released.
struct Readme {
  std::string title, text;
  XpDefinitionNativeTransfer transfer;
  const char* path;
  HalFile file;
  size_t size;
  XpHalReadServices services;
};
static_assert(sizeof(Readme) <= sizeof(XpPluginReadmeStorage) && alignof(Readme) <= 8);
// A plain paged text view, not the book reader. Capped: a README is setup
// notes, not a book, and lives in RAM here.
constexpr size_t MAX_README_BYTES = 16 * 1024;
