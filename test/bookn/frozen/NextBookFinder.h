#pragma once

#include <memory>
#include <string>
#include <vector>

namespace NextBookFinder {

// Collects up to maxCount book files that order after currentBookPath's filename
// (natural sort, same ordering as the file browser) within the same folder.
// Returns bare filenames in sorted order; the current file itself is excluded.
// Single directory pass keeping only the maxCount best matches, so memory stays
// bounded regardless of folder size.
std::vector<std::string> findNextBooks(const std::string& currentBookPath, size_t maxCount);

#ifdef XP_APP_TEST
// Read the rows of a kept end page again (app/epub/children/end_navigation.rs). Returns -1 when the
// directory or its temporary labels are unavailable.
int readNextLabels(const char* folder, const char* currentName, std::unique_ptr<char[]>* labels, size_t capacity);
#endif

}  // namespace NextBookFinder
