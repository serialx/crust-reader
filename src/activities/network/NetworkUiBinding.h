#pragma once
#include <xp_network_owner.h>

#include <string>

class GfxRenderer;
class MappedInputManager;

namespace networkui {
enum class Kind { Text, Header, Subheader, Footer, Progress, Qr, Help, Centered, Wrapped, WrappedBottom, FlowText };
[[gnu::always_inline]] inline Kind wifiKind(uint8_t drawKind) {
  switch (static_cast<XpWifiDrawKind>(drawKind)) {
    case XP_WIFI_DRAW_TEXT:
      return Kind::Text;
    case XP_WIFI_DRAW_CENTERED:
      return Kind::Centered;
    case XP_WIFI_DRAW_FLOW_TEXT:
      return Kind::FlowText;
    case XP_WIFI_DRAW_WRAPPED:
      return Kind::Wrapped;
    case XP_WIFI_DRAW_WRAPPED_BOTTOM:
      return Kind::WrappedBottom;
    case XP_WIFI_DRAW_HEADER:
      return Kind::Header;
    case XP_WIFI_DRAW_SUBHEADER:
      return Kind::Subheader;
    case XP_WIFI_DRAW_FOOTER:
      return Kind::Footer;
    case XP_WIFI_DRAW_HELP:
      return Kind::Help;
  }
  return Kind::Text;
}
// Borrowed only for this paint call; formatted strings stay owned by the caller.
// FlowText: at most two lines, each <=63 bytes; labels[1] and labels[2] loan writable 64-byte buffers.
struct Resource {
  Kind kind;
  const char* labels[4]{};
  const std::string* qr = nullptr;
  uint32_t received = 0, total = 0;
};
void paint(GfxRenderer&, const MappedInputManager&, const XpUiCommand&, XpUiRect, const Resource&);
}  // namespace networkui
