// Direct engine entry points for the original C++ oracles only.
extern "C" {
bool xp_dictionary_open(void*, XpDictionaryView);
uint8_t xp_dictionary_index(XpDictionaryState, bool, void (*)(void*), void*);
uint8_t xp_dictionary_lookup(const XpDictionaryQuery*);
uint8_t xp_dictionary_definition(const XpDictionaryDefinition*);
}
bool Dictionary::open(const char* folderName) {
  return xp_dictionary_open(this, {reinterpret_cast<const uint8_t*>(folderName), folderName ? strlen(folderName) : 0});
}
bool Dictionary::needsIndex() { return xp_dictionary_index(state(), false, nullptr, nullptr) != 0; }
bool Dictionary::buildIndex(void (*yieldFn)(void*), void* ctx, IndexResult* outResult) {
  const auto result = static_cast<IndexResult>(xp_dictionary_index(state(), true, yieldFn, ctx));
  if (outResult) *outResult = result;
  return result == IndexResult::Ok;
}
bool Dictionary::lookup(const char* word, DictionaryBuffer& definitionOut, std::string& matchedHeadwordOut,
                        LookupResult* outResult) {
  const auto io = query(word, &definitionOut, &matchedHeadwordOut);
  const auto result = static_cast<LookupResult>(xp_dictionary_lookup(&io));
  if (outResult) *outResult = result;
  return result == LookupResult::Found;
}

bool Dictionary::readDefinition(const DictLocation& location, DictionaryBuffer& out, LookupResult* outResult,
                                bool append, bool* exceedsLimit) {
  XpDictionaryDataStorage storage;
  XpDictionaryDefinition io;
  xp_dict_data_init(this, &out, {location.offset, location.size, location.found, location.readError}, append, &storage,
                    &io);
  const uint8_t result = xp_dictionary_definition(&io);
  xp_dict_data_drop(io.context);
  const bool capped = result == XP_DICTIONARY_LOOKUP_ENTRY_CAP;
  if (exceedsLimit) *exceedsLimit = capped;
  if (result != XP_DICTIONARY_LOOKUP_FOUND && outResult)
    *outResult = capped ? LookupResult::ReadError : static_cast<LookupResult>(result);
  return result == XP_DICTIONARY_LOOKUP_FOUND;
}
