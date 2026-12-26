#pragma once
#include <cstdint>

// Pinned caller storage holds the HAL file and SDK digest until drop.
extern "C" {
void xp_doc_init(void* storage);
void xp_doc_drop(void* storage);
bool xp_doc_open(void* storage, const uint8_t* path);
uint32_t xp_doc_size(void* storage);
bool xp_doc_seek(void* storage, uint32_t offset);
int32_t xp_doc_read(void* storage, uint8_t* bytes, uint32_t count);
void xp_doc_begin(void* storage);
void xp_doc_add(void* storage, const uint8_t* bytes, uint32_t count);
void xp_doc_finish(void* storage, uint8_t* output);
}
