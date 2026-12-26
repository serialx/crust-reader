#include "ReadingSessionLog.h"

#include <HalClock.h>
#include <HalStorage.h>
#include <KOReaderCredentialStore.h>
#include <KOReaderDocumentId.h>
#include <Logging.h>
#include <Memory.h>
#include <TrustedTime.h>
#include <Utf8.h>

#include <algorithm>
#include <cstdio>
#include <cstring>
#include <ctime>

#include "SyncRequest.h"

namespace {
constexpr char LOG_PATH[] = "/.crosspoint/reading_sessions.jsonl";
constexpr size_t MAX_LINE = 512;
constexpr int MAX_TITLE_BYTES = 80;

// Chip readings outside 2025-2100 were never set, or are a fault.
constexpr int64_t MIN_CHIP_EPOCH = 1735689600;
constexpr int64_t MAX_CHIP_EPOCH = 4102444800;

int utcOffsetMinutes(const time_t at) {
  struct tm local;
  struct tm utc;
  localtime_r(&at, &local);
  gmtime_r(&at, &utc);
  // Reading the UTC fields as local time shifts the result by exactly the zone offset.
  utc.tm_isdst = local.tm_isdst;
  return std::clamp(static_cast<int>((at - mktime(&utc)) / 60), -720, 840);
}

bool isDocumentId(const char* document) {
  return strlen(document) == 32 && strspn(document, "0123456789abcdefABCDEF") == 32;
}

// The clock chip's UTC epoch while it holds a plausible date.
bool chipEpoch(int64_t& out) {
  time_t chip = 0;
  if (!halClock.utcNow(chip) || chip < MIN_CHIP_EPOCH || chip >= MAX_CHIP_EPOCH) return false;
  out = static_cast<int64_t>(chip);
  return true;
}
}  // namespace

int64_t readingSessionLog::clockNow(bool* fromChip) {
  // Sessions follow the status bar clock where there is one. The trusted clock never steps back,
  // so once it ran ahead it kept stamping sessions ahead after the chip and SNTP were right (#4641).
  int64_t chip = 0;
  const bool useChip = chipEpoch(chip);
  if (fromChip) *fromChip = useChip;
  return useChip ? chip : trustedtime::trustedNow();
}

bool readingSessionLog::append(const std::string& document, const std::string& bookPath, const std::string& title,
                               const int64_t startTime, const bool startFromChip, const uint32_t seconds,
                               const uint16_t startProgressBp, const uint16_t endProgressBp) {
  if (!isDocumentId(document.c_str())) return false;
  SessionLine entry{startTime, seconds, utcOffsetMinutes(static_cast<time_t>(startTime)), {}, startFromChip};
  memcpy(entry.document, document.data(), 32);
  const auto label =
      syncText(title.data(), utf8SafeTruncateBuffer(title.data(), std::min<int>(title.size(), MAX_TITLE_BYTES)));
  // One spare byte in front for a newline that ends an unfinished line already in the log.
  const auto buffer = makeUniqueNoThrow<char[]>(MAX_LINE + 2);
  if (!buffer) return false;
  char* line = buffer.get() + 1;
  size_t length =
      xp_session_encode(line, MAX_LINE - 1, &entry, syncText(bookPath), label, startProgressBp, endProgressBp);
  if (length == 0) {
    // The uploader skips lines longer than its buffer, so a very long path is left out.
    length = xp_session_encode(line, MAX_LINE - 1, &entry, {}, label, startProgressBp, endProgressBp);
  }
  if (length == 0) return false;
  line[length++] = '\n';

  Storage.mkdir("/.crosspoint");
  HalFile file = Storage.open(LOG_PATH, O_RDWR | O_CREAT | O_APPEND);
  if (!file) {
    LOG_ERR("RSL", "Failed to open the reading session log");
    return false;
  }
  const size_t sizeBefore = file.size();
  // A power cut can leave an unfinished line, which would swallow this record.
  char last = '\n';
  if (sizeBefore && (!file.seek(sizeBefore - 1) || file.read(&last, 1) != 1)) return false;
  if (last != '\n') {
    *--line = '\n';
    ++length;
  }
  const bool written = file.write(line, length) == length;
  // A partial line would swallow the next session appended after it.
  if (!written) file.truncate(sizeBefore);
  file.close();
  if (!written) LOG_ERR("RSL", "Failed to append a reading session");
  return written;
}

extern "C" int64_t xp_reader_clock(bool* chip) { return readingSessionLog::clockNow(chip); }

extern "C" void xp_reader_history(XpAppText path, XpAppText title, int64_t start, bool chip, uint32_t seconds,
                                  uint16_t from, uint16_t to) {
  const std::string book(reinterpret_cast<const char*>(path.data), path.len);
  const auto document = KOREADER_STORE.getMatchMethod() == DocumentMatchMethod::BINARY
                            ? KOReaderDocumentId::calculate(book)
                            : KOReaderDocumentId::calculateFromFilename(book);
  const std::string label(reinterpret_cast<const char*>(title.data), std::min<size_t>(title.len, MAX_TITLE_BYTES));
  readingSessionLog::append(document, book, label, start, chip, seconds, from, to);
}
