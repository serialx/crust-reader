#pragma once
#include "DialogActivity.h"
class ConfirmationActivity : public DialogActivity {
  std::string heading, body, cancelLabel, confirmLabel;

 public:
  ConfirmationActivity(GfxRenderer&, MappedInputManager&, const std::string& heading, const std::string& body,
                       const std::string& cancelLabel = {}, const std::string& confirmLabel = {});
  XpDialogLaunch launch() const override;
  void releaseLaunch() override;
};

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
class ListBandPresentation;
std::unique_ptr<ListBandPresentation> prepareConfirmationFrame(GfxRenderer&, const MappedInputManager&,
                                                               const char* heading, const char* body,
                                                               uint8_t selection);
#endif
