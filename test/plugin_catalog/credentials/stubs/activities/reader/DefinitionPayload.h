#pragma once
// The README transfer type only; the plugin README view is not exercised.
#include <cstdint>
#include <string>
struct XpDefinitionNativeTransfer {
  enum class TextKind : uint8_t { Copy, Move };
  const std::string* title;
  union Text {
    const std::string* copy;
    std::string* move;
  } text;
  TextKind kind;
  bool html;
};
