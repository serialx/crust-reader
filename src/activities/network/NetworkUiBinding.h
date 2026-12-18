#pragma once
#include <xp_network_owner.h>

class GfxRenderer;
class MappedInputManager;

namespace networkui {
enum class Kind { Text, Header, Subheader, Footer };
struct Resource {
  Kind kind;
  const char* labels[4]{};
};
void progress(const GfxRenderer&, XpUiRect, uint32_t received, uint32_t total);
void paint(GfxRenderer&, const MappedInputManager&, const XpUiCommand&, XpUiRect, const Resource&);
}  // namespace networkui
