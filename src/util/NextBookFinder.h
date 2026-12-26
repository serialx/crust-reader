#pragma once

#include <memory>
namespace NextBookFinder {

#ifdef XP_APP_TEST
// Read the rows of a kept end page again (app/epub/children/end_navigation.rs). Returns -1 when the
// directory or its temporary labels are unavailable.
int readNextLabels(const char* folder, const char* currentName, std::unique_ptr<char[]>* labels, size_t capacity);
#endif

}  // namespace NextBookFinder
