#include "SdFirmwareUpdateActivity.h"

#include <Arduino.h>
#include <GfxRenderer.h>
#include <HalStorage.h>
#include <I18n.h>
#include <Logging.h>
#include <esp_ota_ops.h>

#include "MappedInputManager.h"
#include "activities/home/FileBrowserActivity.h"
#include "activities/util/ConfirmationActivity.h"
#include "components/UITheme.h"
#include "fontIds.h"
#include "network/FirmwareFlasher.h"

void SdFirmwareUpdateActivity::onEnter() {
  UpdateUiActivity::onEnter();
  // Build-identity marker — confirms which firmware build owns the SD update flow.
  LOG_INF("FW", "SdFirmwareUpdateActivity build=%s %s recovery=%d", __DATE__, __TIME__, model.recovery ? 1 : 0);

  launchPicker();
}

void SdFirmwareUpdateActivity::launchPicker() {
  // Reuse the standard file browser, restricted to .bin files only.
  startActivityForResult(
      std::make_unique<FileBrowserActivity>(renderer, mappedInput, "/", FileBrowserActivity::Mode::PickFirmware),
      [this](const ActivityResult& result) { onPickerResult(result); });
}

void SdFirmwareUpdateActivity::onPickerResult(const ActivityResult& result) {
  if (result.isCancelled) {
    const auto action = serviceResult(XP_UI_UPDATE_PICKED, 1, 0);
    performAction(static_cast<XpUiUpdateAction>(action), 0);
    return;
  }

  const auto* path = std::get_if<FilePathResult>(&result.data);
  if (!path) {
    LOG_ERR("FW", "Picker returned no path");
    const auto action = serviceResult(XP_UI_UPDATE_PICKED, 0, 0);
    performAction(static_cast<XpUiUpdateAction>(action), 0);
    return;
  }
  firmwarePath = path->path;
  LOG_DBG("FW", "Selected: %s", firmwarePath.c_str());

  if (!validateFirmware()) {
    notify(XP_UI_UPDATE_VALIDATED, 0);
    requestUpdate();
    return;
  }
  promptConfirmation();
}

bool SdFirmwareUpdateActivity::validateFirmware() {
  // Keep the closed size probe alive through validation and error reporting.
  struct Probe {
    SdFirmwareUpdateActivity& screen;
    HalFile file;
  } probe{*this, {}};
  XpUiFirmware binding{.activity = &probe,
                       .validate =
                           [](void* owner, void* storage, XpImageValidation* job) {
                             auto& input = *static_cast<Probe*>(owner);
                             input.screen.requestUpdateAndWait();
                             return input.screen.prepareValidation(input.file, storage, job);
                           },
                       .destroy = firmware_flash::destroy};
  const auto status = firmwareResult(XP_UI_UPDATE_PICKED, 0, 1, binding);
  if (status == UINT32_MAX) return false;
  const auto vr = static_cast<firmware_flash::Result>(status);
  if (vr != firmware_flash::Result::OK) {
    LOG_ERR("FW", "image validation failed: %s", firmware_flash::resultName(vr));
    if (vr == firmware_flash::Result::TOO_LARGE) {
      errorMessage = tr(STR_FIRMWARE_TOO_LARGE);
    } else if (vr == firmware_flash::Result::TOO_SMALL) {
      errorMessage = tr(STR_FIRMWARE_TOO_SMALL);
    } else if (vr == firmware_flash::Result::BAD_CHIP || vr == firmware_flash::Result::WRONG_BOARD) {
      errorMessage = tr(STR_FIRMWARE_WRONG_DEVICE);
    } else {
      errorMessage = tr(STR_INVALID_FIRMWARE);
    }
    return false;
  }
  return true;
}

bool SdFirmwareUpdateActivity::prepareValidation(HalFile& file, void* storage, XpImageValidation* job) {
  if (!Storage.openFileForRead("FW", firmwarePath.c_str(), file) || !file) {
    errorMessage = tr(STR_FIRMWARE_FILE_OPEN_FAILED);
    return false;
  }
  firmwareSize = file.fileSize();
  file.close();

  // Resolve the next-update partition directly via the OTA API. Previously this
  // probed via Update.begin(firmwareSize)/Update.abort() to learn the partition
  // size, which had the side effect of erasing partition state and was wasted
  // work since we only need the size bound for validation here.
  const esp_partition_t* dest = esp_ota_get_next_update_partition(nullptr);
  if (!dest) {
    LOG_ERR("FW", "no next-update partition available");
    errorMessage = tr(STR_INVALID_FIRMWARE);
    return false;
  }
  const size_t partitionLimit = dest->size;
  if (firmwareSize > partitionLimit) {
    LOG_ERR("FW", "firmware (%u bytes) exceeds partition (%u bytes)", static_cast<unsigned>(firmwareSize),
            static_cast<unsigned>(partitionLimit));
    errorMessage = tr(STR_FIRMWARE_TOO_LARGE);
    return false;
  }

  firmware_flash::prepareValidation(storage, job, firmwarePath.c_str(), partitionLimit);
  return true;
}

void SdFirmwareUpdateActivity::promptConfirmation() {
  {
    notify(XP_UI_UPDATE_VALIDATED, 1);
  }
  // Show "Update firmware?" with the file path as the body line.
  std::string heading = tr(STR_FIRMWARE_UPDATE_PROMPT);
  // Use the basename only to keep the body short.
  std::string body = firmwarePath;
  const auto pos = body.find_last_of('/');
  if (pos != std::string::npos) body = body.substr(pos + 1);

  startActivityForResult(std::make_unique<ConfirmationActivity>(renderer, mappedInput, heading, body),
                         [this](const ActivityResult& result) { onConfirmationResult(result); });
}

void SdFirmwareUpdateActivity::onConfirmationResult(const ActivityResult& confirmation) {
  if (confirmation.isCancelled) {
    const auto action = serviceResult(XP_UI_UPDATE_CONFIRMED, 1);
    performAction(static_cast<XpUiUpdateAction>(action), 0);
    return;
  }

  XpUiFirmware binding{.activity = this,
                       .write =
                           [](void* owner, void* storage, XpImageWrite* job) {
                             auto& self = *static_cast<SdFirmwareUpdateActivity*>(owner);
                             self.notify(XP_UI_UPDATE_PROGRESS, 0, self.firmwareSize);
                             self.requestUpdateAndWait();
                             self.prepareWrite(storage, job);
                           },
                       .destroy = firmware_flash::destroy};
  const auto status = firmwareResult(XP_UI_UPDATE_CONFIRMED, 0, 0, binding);
  const auto result =
      status == UINT32_MAX ? firmware_flash::Result::WRITE_FAIL : static_cast<firmware_flash::Result>(status);
  if (result != firmware_flash::Result::OK) {
    LOG_ERR("FW", "flash failed: %s", firmware_flash::resultName(result));
    // BAD_CHIP / WRONG_BOARD here is the TOCTOU re-validation catching a
    // wrong-device image the pre-confirmation pass missed (e.g. the SD card
    // was swapped).
    errorMessage = result == firmware_flash::Result::BAD_CHIP || result == firmware_flash::Result::WRONG_BOARD
                       ? tr(STR_FIRMWARE_WRONG_DEVICE)
                       : tr(STR_FIRMWARE_WRITE_FAILED);
    notify(XP_UI_UPDATE_INSTALLED, 1);
    requestUpdate();
    return;
  }

  LOG_INF("FW", "SD firmware update complete, restarting");
  {
    notify(XP_UI_UPDATE_INSTALLED, 0);
  }
  requestUpdateAndWait();
  delay(1500);
  ESP.restart();
}

void SdFirmwareUpdateActivity::prepareWrite(void* storage, XpImageWrite* job) {
  LOG_INF("FW", "SD update: %s (%u bytes)", firmwarePath.c_str(), static_cast<unsigned>(firmwareSize));

  auto progressCb = +[](size_t written, size_t total, void* ctx) {
    auto* self = static_cast<SdFirmwareUpdateActivity*>(ctx);
    self->notify(XP_UI_UPDATE_PROGRESS, written, total);
    // immediate=true: wake the render task directly. We're in a tight sync
    // loop so the main loop won't drain the requestedUpdate flag for us.
    self->requestUpdate(true);
  };

  firmware_flash::prepareWrite(storage, job, firmwarePath.c_str(), progressCb, this);
}

void SdFirmwareUpdateActivity::performAction(XpUiUpdateAction action, int32_t) {
  if (action == XP_UI_UPDATE_FINISH)
    finish();
  else if (action == XP_UI_UPDATE_PICKER)
    launchPicker();
}
const char* SdFirmwareUpdateActivity::dynamicText(uint32_t handle) const {
  return handle == 0x40000013 ? errorMessage.c_str() : "";
}
