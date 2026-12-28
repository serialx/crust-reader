#pragma once
#include <cstddef>
constexpr int MALLOC_CAP_SPIRAM = 1 << 10, MALLOC_CAP_INTERNAL = 1 << 11, MALLOC_CAP_8BIT = 4;
size_t heap_caps_get_largest_free_block(int);
size_t heap_caps_get_free_size(int);
constexpr int MALLOC_CAP_DEFAULT = 1 << 12;
