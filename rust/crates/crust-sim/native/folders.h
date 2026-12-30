#pragma once
#include <xp_sd_physical.h>

// The single-threaded board keeps FsFile inside the SdFat translation unit.
// HalFile::Impl owns the slot from construction to destruction.
bool directoryNext(XpSdFileSlot* parent, XpSdFileSlot* entry);
void directoryRewind(XpSdFileSlot*);
bool directoryIsFolder(XpSdFileSlot*);
size_t directoryName(XpSdFileSlot*, char*, size_t);
size_t cardPosition(XpSdFileSlot*);
bool cardReadError(XpSdFileSlot*);
size_t cardWrite(XpSdFileSlot*, const uint8_t*, size_t);
void cardFlush(XpSdFileSlot*);
bool cardSeek(XpSdFileSlot*, size_t);
uint64_t cardFileSize(XpSdFileSlot*);
uint32_t cardModified(XpSdFileSlot*);
bool cardClose(XpSdFileSlot*);
bool cardExists(const char*);
bool cardRemove(const char*);
bool cardRename(const char*, const char*);
bool cardWriteAtomic(const char*, const uint8_t*, size_t);
bool cardOpenWrite(XpSdFileSlot*, const char*);
bool cardMkdir(const char*, bool parents);
bool cardRmdir(const char*);
bool cardRemoveTree(const char*);
