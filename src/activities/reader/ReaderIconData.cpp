#include <BoardConfig.h>
#include <FreeInkUIIcon.h>
#include <xp_ui_reader_chrome.h>

#include "components/icons/cover.h"
#include "components/icons/listIcons.h"
#include "components/icons/readerToolbarIcons.h"
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
#include <GfxRenderer.h>
extern GfxRenderer renderer;
#endif

const XpReaderIcons XP_READER_ICONS{icon_bookmark_32_bits,
                                    icon_trash_2_24_bits,
                                    {icon_reader_contents_24_bits, icon_reader_text_24_bits, icon_reader_more_24_bits,
                                     icon_reader_back_24_bits, icon_reader_next_24_bits},
                                    {icon_settings_32_bits, icon_smartphone_32_bits, icon_book_open_32_bits,
                                     icon_pointer_32_bits, icon_library_32_bits, icon_wifi_32_bits},
                                    [] { return freeink::ui::lucideDeleteIcon28().data; },
                                    []() -> XpUiPlan* {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
                                      return renderer.currentPlan();
#else
                                      return nullptr;
#endif
                                    },
                                    CoverIcon};
