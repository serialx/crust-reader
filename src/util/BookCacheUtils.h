#pragma once

#include <string>

// Resolve before deleting the source, while its identity is still readable.
std::string getBookCachePath(const std::string& path);

// Clears the reading cache for a book file if its extension is recognised
// (EPUB, XTC, or TXT). Does nothing for other file types.
void clearBookCache(const std::string& path);

// Returns true if the directory name matches a book cache entry.
bool isBookCacheDirectoryName(const char* name);

void sleepImageChanged(const char* path);

// Delete a local book and its local clipping state after the file is removed.
bool removeBookFile(const std::string& path);
