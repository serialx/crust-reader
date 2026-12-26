#pragma once

#include <cstddef>

namespace screenHeap {
void measured(const char* operation);
void beginSource(size_t denied);
size_t endSource();
void beginSequence();
void printSequence();
void beginBand();
void endBand();
bool releasedInOrder(const size_t* expected, size_t count);
void beginPreparation();
void endPreparation();
void failAfter(size_t count);
size_t preparationRequests();
size_t heldBytes();
bool injected();
void requireReleased();
}  // namespace screenHeap
