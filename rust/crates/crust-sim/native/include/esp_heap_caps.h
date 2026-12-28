#pragma once
#include <cstddef>
constexpr int MALLOC_CAP_SPIRAM = 1, MALLOC_CAP_INTERNAL = 2, MALLOC_CAP_8BIT = 4;
size_t heap_caps_get_largest_free_block(int);
size_t heap_caps_get_free_size(int);
