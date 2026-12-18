#pragma once

#include <BoardConfig.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !XP_STRIP_RENDER && !defined(XP_APP_TEST)
#include <xp_app.h>

class OptionPopup;
struct PresentationSource;
const PresentationSource* dictionaryOptionSource(const void* selection, const void* definition);
void forgetDictionaryOptions(const void* definition, const OptionPopup& options);
struct DictionaryRows;
struct DictionarySample {
  XpAppText message;
  uint16_t percent;
  bool charging;
  char clock[10];
};
using CaptureDictionary = DictionaryRows* (*)(const void*, const DictionarySample*, bool, XpAppText* firstPage);

extern "C" void xp_native_dictionary_publish(void* storage, const void* owner, CaptureDictionary capture,
                                             const DictionarySample* sample, bool inlineActions);
#endif
