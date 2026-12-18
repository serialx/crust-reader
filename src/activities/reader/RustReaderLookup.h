#pragma once
#include <xp_epub_session.h>

class GfxRenderer;
class MappedInputManager;

namespace readerLookup {
void init(XpEpubLookupStorage* storage, XpAppText query);
void drop(XpEpubLookupStorage* storage);
XpDictionaryRequest open(XpEpubLookupStorage* storage);
XpDictionaryRequest index(XpEpubLookupStorage* storage);
XpDictionaryRequest find(XpEpubLookupStorage* storage);
void discard(XpEpubLookupStorage* storage);
uint8_t payloadLookup(XpDefinitionPayloadStorage*, XpEpubLookupStorage*, XpAppTextSink, void*, uint8_t*);
XpDictionaryRequest payloadFind(XpDefinitionPayloadStorage*, uint8_t, XpEpubLookupStorage*, XpAppText);
#ifdef XP_APP_TEST
void directionalHints(GfxRenderer& renderer, const MappedInputManager& input, const XpAppText* labels);
#endif
void popupLayout(const GfxRenderer& renderer, XpUiDictionaryPopup* out);
}  // namespace readerLookup
