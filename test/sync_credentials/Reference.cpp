// Keep the reference in a separate translation unit so both sides can use the same codec.
#define KOReaderCredentialStore FrozenAccount
#define KOReaderStorage FrozenStorage

#include "Compatibility.h"
#include "Exercise.h"
#include "frozen/KOReaderCredentialStore.cpp"
Snapshot reference(const std::string& input, const std::string& edit) { return exercise(KOREADER_STORE, input, edit); }
