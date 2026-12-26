#pragma once

#include <xp_epub_session.h>

class PreparedScreenText;
extern "C" {
PreparedScreenText* xp_native_dictionary_labels_prepare();
bool xp_native_dictionary_labels_next(PreparedScreenText*);
bool xp_native_dictionary_labels_finish(PreparedScreenText*);
bool xp_native_definition_band_begin(const XpDefinitionPayloadStorage*, int32_t page, XpAppText*, XpAppText*);
}
