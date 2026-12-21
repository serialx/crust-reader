#pragma once
#include <PresentationSource.h>

#include <cstddef>
#include <type_traits>

namespace layout {
using Source = PresentationSource;
using Rows = PresentationRows;
using Ops = DetachedRows::Operations;
constexpr auto WORD = sizeof(void*);
constexpr auto TAIL = FREEINK_DEVICE_X3 ? 6 : 5;

static_assert(std::is_standard_layout_v<Source> && sizeof(Source) == 2 * WORD && alignof(Source) == WORD);
static_assert(offsetof(Source, owner) == 0 && offsetof(Source, replay) == WORD);
static_assert(std::is_standard_layout_v<Rows> && sizeof(Rows) == 4 * WORD && alignof(Rows) == WORD);
static_assert(offsetof(Rows, owner) == 0 && offsetof(Rows, paint) == WORD);
static_assert(offsetof(Rows, popup) == 2 * WORD && offsetof(Rows, redrawScratch) == 3 * WORD);
static_assert(std::is_standard_layout_v<Ops> && sizeof(Ops) == (TAIL + 1) * WORD && alignof(Ops) == WORD);
static_assert(offsetof(Ops, band) == 0 && offsetof(Ops, release) == WORD);
static_assert(offsetof(Ops, prepare) == 2 * WORD && offsetof(Ops, releasePixels) == 3 * WORD);
static_assert(offsetof(Ops, redrawScratch) == 4 * WORD);
#if FREEINK_DEVICE_X3
static_assert(offsetof(Ops, planBytes) == 5 * WORD);
#endif
static_assert(offsetof(Ops, allBandsPrepared) == TAIL * WORD);
static_assert(!std::is_copy_constructible_v<DetachedRows> && !std::is_copy_assignable_v<DetachedRows>);
}  // namespace layout
