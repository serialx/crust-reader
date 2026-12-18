#pragma once
#ifndef CROSSPOINT_UI_ORACLE
#error "KOReader fixture entry is only for ui_oracle"
#endif

#include <Epub.h>
#include <I18n.h>
#include <Memory.h>
#include <xp_ui_koreader.h>

extern "C" void xp_ko_auth_fixture(bool signup, uint8_t phase);

extern "C" void xp_reader_sync_fixture(uint8_t phase, uint8_t message, void (*result)(void*));
void seedReaderSyncResult(void*);

struct UiOracleKOReader {
  static void enter(GfxRenderer& renderer, MappedInputManager& input, std::string_view name) {
    if (name.starts_with("koauth-")) {
      const bool signup = name.starts_with("koauth-signup-");
      xp_ko_auth_fixture(signup, name.ends_with("-success")  ? XP_KO_AUTHENTICATED
                                 : name.ends_with("-failed") ? XP_KO_FAILED
                                                             : XP_KO_AUTHENTICATING);
      return;
    }
    XpKoPhase phase = XP_KO_SYNCING;
    XpKoMessage message = XP_KO_HASH;
    if (name == "kosync-fetch") message = XP_KO_FETCH;
    if (name == "kosync-clippings") message = XP_KO_CLIPPINGS;
    if (name == "kosync-uploading") {
      phase = XP_KO_UPLOADING;
      message = XP_KO_UPLOAD;
    }
    if (name == "kosync-uploaded") phase = XP_KO_UPLOADED;
    if (name == "kosync-synced") phase = XP_KO_SYNCHRONIZED;
    if (name == "kosync-missing") phase = XP_KO_MISSING;
    if (name == "kosync-credentials") phase = XP_KO_NO_CREDENTIALS;
    if (name == "kosync-failed") {
      phase = XP_KO_FAILED;
      message = XP_KO_HASH_FAILED;
    }
    if (name == "kosync-result") {
      phase = XP_KO_RESULT;
      auto book = std::make_shared<Epub>("/Oracle.epub", "/.crosspoint");
      book->setupCacheDir();
      if (!book->load(true, true)) return;
    }
    xp_reader_sync_fixture(phase, message, seedReaderSyncResult);
  }
};
