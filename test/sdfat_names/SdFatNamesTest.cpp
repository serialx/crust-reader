// Lists, lookups and saves on a FAT32 card in memory, with the SdFat that the firmware builds.
// A cut-off delete or rename can leave the long-name slots of a file without its short entry. The cases
// are the directory layouts and cut points of that investigation, and random complete operations.
// SDFAT_NAMES_BEFORE is the same test against SdFat without the name patches: it expects the short lists.
#include <gtest/gtest.h>

#include <algorithm>
#include <array>
#include <cstring>
#include <functional>
#include <map>
#include <random>
#include <set>
#include <string>
#include <vector>

#include "FsLib/FsLib.h"

namespace {
#ifdef SDFAT_NAMES_BEFORE
constexpr bool PATCHED = false;
#else
constexpr bool PATCHED = true;
#endif
// The lookup starts again with the entry that breaks a long name (patch 0006).
#if defined(SDFAT_NAMES_BEFORE) || defined(SDFAT_NAMES_WITHOUT_RESTART)
constexpr bool RESTARTS = false;
#else
constexpr bool RESTARTS = true;
#endif

uint32_t clockMs;
}  // namespace

extern "C" uint32_t millis() { return clockMs += 7; }
extern "C" uint32_t micros() { return clockMs * 1000; }

namespace {
using Sector = std::array<uint8_t, 512>;

uint32_t little(const uint8_t* bytes, int count) {
  uint32_t value = 0;
  while (count--) value = value << 8 | bytes[count];
  return value;
}

// 40 MB with one sector per cluster, so that a short directory already crosses sectors and clusters.
constexpr uint32_t SECTORS = 81920, RESERVED = 32, FAT_SECTORS = 631, DATA = RESERVED + 2 * FAT_SECTORS;

struct Card final : FsBlockDeviceInterface {
  std::map<uint32_t, Sector> sectors;
  long writes = 0;
  long cut = -1;  // power is lost after this many writes
  uint64_t trace = 14695981039346656037ull;

  Card() {
    Sector& boot = sectors[0];
    const uint8_t head[] = {0xEB, 0x58, 0x90, 'M', 'S', 'D', 'O', 'S', '5', '.', '0', 0, 2, 1, RESERVED, 0, 2};
    std::copy(std::begin(head), std::end(head), boot.begin());
    boot[21] = 0xF8;
    put(boot, 32, SECTORS);
    put(boot, 36, FAT_SECTORS);
    boot[44] = 2;  // root cluster
    boot[48] = 1;  // FSInfo sector
    std::memcpy(&boot[82], "FAT32   ", 8);
    boot[510] = 0x55, boot[511] = 0xAA;
    Sector& info = sectors[1];
    put(info, 0, 0x41615252), put(info, 484, 0x61417272), put(info, 508, 0xAA550000);
    put(info, 488, 0xFFFFFFFF), put(info, 492, 0xFFFFFFFF);
    for (uint32_t fat : {RESERVED, RESERVED + FAT_SECTORS}) {
      put(sectors[fat], 0, 0x0FFFFFF8), put(sectors[fat], 4, 0x0FFFFFFF), put(sectors[fat], 8, 0x0FFFFFFF);
    }
  }
  static void put(Sector& sector, int at, uint32_t value) {
    for (int i = 0; i < 4; i++) sector[at + i] = value >> 8 * i;
  }

  bool isBusy() override { return false; }
  bool syncDevice() override { return true; }
  Sector_t sectorCount() override { return SECTORS; }
  bool readSector(Sector_t sector, uint8_t* out) override { return readSectors(sector, out, 1); }
  bool readSectors(Sector_t sector, uint8_t* out, size_t count) override {
    for (size_t i = 0; i < count; i++) {
      auto found = sectors.find(sector + i);
      if (found == sectors.end())
        std::memset(out + 512 * i, 0, 512);
      else
        std::copy(found->second.begin(), found->second.end(), out + 512 * i);
    }
    return true;
  }
  bool writeSector(Sector_t sector, const uint8_t* in) override { return writeSectors(sector, in, 1); }
  bool writeSectors(Sector_t sector, const uint8_t* in, size_t count) override {
    for (size_t i = 0; i < count; i++, in += 512) {
      writes++;
      if (cut >= 0 && writes > cut) continue;
      std::copy(in, in + 512, sectors[sector + i].begin());
      const uint32_t number = sector + i;
      for (int k = 0; k < 4; k++) mix(number >> 8 * k);
      for (int k = 0; k < 512; k++) mix(in[k]);
    }
    return true;
  }
  void mix(uint8_t byte) { trace = (trace ^ byte) * 1099511628211ull; }

  // The raw directory, read without SdFat.
  uint32_t next(uint32_t cluster) {
    return little(&sectors[RESERVED + cluster / 128][cluster % 128 * 4], 4) & 0x0FFFFFFF;
  }
  struct Slot {
    uint32_t sector, offset;
    const uint8_t* bytes(Card& card) const { return &card.sectors[sector][offset]; }
  };
  std::vector<Slot> slots(uint32_t cluster = 2) {
    std::vector<Slot> out;
    for (; cluster >= 2 && cluster < 0x0FFFFFF8; cluster = next(cluster)) {
      for (uint32_t offset = 0; offset < 512; offset += 32) {
        const Slot slot{DATA + cluster - 2, offset};
        if (!slot.bytes(*this)[0]) return out;
        out.push_back(slot);
      }
    }
    return out;
  }
  void poke(int slot, int offset, uint8_t value) {
    const Slot at = slots()[slot];
    sectors[at.sector][at.offset + offset] = value;
  }
  void freeSlots(std::initializer_list<int> list) {
    for (int slot : list) poke(slot, 0, 0xE5);
  }

  struct Folder {
    int files = 0;    // short entries, without "." and ".."
    int orphans = 0;  // long-name slots that belong to no short entry
    std::vector<uint32_t> folders;
  };
  Folder raw(uint32_t cluster = 2) {
    Folder out;
    int run = 0, order = 0;
    uint8_t sum = 0;
    const auto drop = [&] { out.orphans += run, run = 0; };
    for (const Slot& slot : slots(cluster)) {
      const uint8_t* entry = slot.bytes(*this);
      if (entry[0] == 0xE5) {
        drop();
      } else if ((entry[11] & 0x3F) == 0x0F) {
        if (entry[0] & 0x40) {
          drop();
        } else if (!run || (entry[0] & 31) != order - 1 || entry[13] != sum) {
          drop();
          out.orphans++;
          continue;
        }
        run++, order = entry[0] & 31, sum = entry[13];
      } else {
        uint8_t wanted = 0;
        for (int i = 0; i < 11; i++) wanted = uint8_t((wanted << 7) + (wanted >> 1) + entry[i]);
        if (run && (order != 1 || sum != wanted)) drop();
        run = 0;
        if (entry[0] == '.') continue;
        out.files++;
        if (entry[11] & 0x10) out.folders.push_back(little(entry + 20, 2) << 16 | little(entry + 26, 2));
      }
    }
    drop();
    return out;
  }
  // Every cluster that the FAT marks as used belongs to exactly one file or folder.
  void expectSoundFat() {
    std::set<uint32_t> owned;
    const std::function<void(uint32_t)> claim = [&](uint32_t cluster) {
      for (; cluster >= 2 && cluster < 0x0FFFFFF8; cluster = next(cluster)) {
        ASSERT_TRUE(owned.insert(cluster).second) << "two owners of cluster " << cluster;
      }
    };
    const std::function<void(uint32_t)> walk = [&](uint32_t folder) {
      claim(folder);
      for (const Slot& slot : slots(folder)) {
        const uint8_t* entry = slot.bytes(*this);
        if (entry[0] == 0xE5 || entry[0] == '.' || (entry[11] & 0x3F) == 0x0F) continue;
        const uint32_t first = little(entry + 20, 2) << 16 | little(entry + 26, 2);
        if (entry[11] & 0x10)
          walk(first);
        else if (first)
          claim(first);
      }
    };
    walk(2);
    uint32_t used = 0;
    for (uint32_t cluster = 2; cluster < FAT_SECTORS * 128; cluster++) used += next(cluster) != 0;
    EXPECT_EQ(used, owned.size()) << "lost clusters";
  }
};

using List = std::vector<std::string>;

// One operation on a freshly mounted card, as after a restart. Static, so that its caches start as zeros.
FsVolume& mount(Card& card) {
  static FsVolume volume;
  // The card has no partition table.
  if (!volume.begin(&card, true, 0)) throw std::runtime_error("mount failed");
  return volume;
}

// The loop of the firmware: the first closed file is the end.
List list(Card& card, const std::string& path = "/") {
  List out;
  FsFile folder = mount(card).open(path.c_str(), O_RDONLY);
  char name[300];
  for (FsFile file = folder.openNextFile(); file; file = folder.openNextFile()) {
    file.getName(name, sizeof name);
    out.emplace_back(name);
  }
  return out;
}
bool save(Card& card, const std::string& path, int size = 5) {
  FsFile file = mount(card).open(path.c_str(), O_RDWR | O_CREAT | O_TRUNC);
  const std::string bytes(size, 'x');
  const bool written = file && (!size || file.write(bytes.data(), size) == size_t(size));
  return file.close() && written;
}
bool opens(Card& card, const std::string& path) { return bool(mount(card).open(path.c_str(), O_RDONLY)); }
bool removeFile(Card& card, const std::string& path) { return mount(card).remove(path.c_str()); }
bool makeFolder(Card& card, const std::string& path) { return mount(card).mkdir(path.c_str()); }
bool renameFile(Card& card, const std::string& from, const std::string& to) {
  return mount(card).rename(from.c_str(), to.c_str());
}
// SDCardManager::removeDir of the SDK.
bool removeTree(FsVolume& volume, const std::string& path) {
  FsFile folder = volume.open(path.c_str());
  if (!folder || !folder.isDirectory()) return false;
  char name[128];
  for (FsFile file = folder.openNextFile(); file; file = folder.openNextFile()) {
    if (!file.getName(name, sizeof name)) return false;
    const std::string child = path + "/" + name;
    if (file.isDirectory() ? !removeTree(volume, child) : !volume.remove(child.c_str())) return false;
  }
  return volume.rmdir(path.c_str());
}
bool removeFolder(Card& card, const std::string& path) { return removeTree(mount(card), path); }

const std::string FIRST = "/The long name of a book to delete.epub", SECOND = "/Another long name of a book.epub",
                  THIRD = "/Third book with a name.epub";

// Slots: 0-1 Books, 2 sleep, 3-6 FIRST, 7 one.txt, 8 two.txt, 9-12 SECOND, 13 readme.txt, 14-17 THIRD.
Card base() {
  clockMs = 12345;
  Card card;
  EXPECT_TRUE(makeFolder(card, "/Books") && makeFolder(card, "/sleep") && save(card, FIRST, 900) &&
              save(card, "/one.txt") && save(card, "/two.txt") && save(card, SECOND, 900) &&
              save(card, "/readme.txt") && save(card, THIRD, 9));
  EXPECT_EQ(card.slots().size(), 18u);
  card.writes = 0;
  return card;
}

struct Layout {
  const char* name;
  std::function<void(Card&)> make;
  List names;
  size_t before;  // length of the list without the patch
};

const std::vector<Layout>& layouts() {
  static const auto orphan = [](Card& card) { card.freeSlots({6}); };
  static const std::vector<Layout> all = {
      {"clean card",
       [](Card&) {},
       {"Books", "sleep", "The long name of a book to delete.epub", "one.txt", "two.txt",
        "Another long name of a book.epub", "readme.txt", "Third book with a name.epub"},
       8},
      {"leftover long name, a deleted slot behind it",
       orphan,
       {"Books", "sleep", "one.txt", "two.txt", "Another long name of a book.epub", "readme.txt",
        "Third book with a name.epub"},
       7},
      {"then a new short name",
       [](Card& card) { orphan(card), save(card, "/x.bmp"); },
       {"Books", "sleep", "x.bmp", "one.txt", "two.txt", "Another long name of a book.epub", "readme.txt",
        "Third book with a name.epub"},
       2},
      {"then a new long name",
       [](Card& card) { orphan(card), save(card, "/qa-long-name-probe.bmp"); },
       {"Books", "sleep", "one.txt", "two.txt", "Another long name of a book.epub", "readme.txt",
        "Third book with a name.epub", "qa-long-name-probe.bmp"},
       8},
      {"new short name deleted again",
       [](Card& card) { orphan(card), save(card, "/x.bmp"), removeFile(card, "/x.bmp"); },
       {"Books", "sleep", "one.txt", "two.txt", "Another long name of a book.epub", "readme.txt",
        "Third book with a name.epub"},
       7},
      {"wrong checksum in every part of a name",
       [](Card& card) { card.poke(3, 13, 0), card.poke(4, 13, 0), card.poke(5, 13, 0); },
       {"Books", "sleep", "THE_LO~1.EPU", "one.txt", "two.txt", "Another long name of a book.epub", "readme.txt",
        "Third book with a name.epub"},
       2},
      {"wrong checksum in the first part only",
       [](Card& card) { card.poke(3, 13, 0); },
       {"Books", "sleep", "THE_LO~1.EPU", "one.txt", "two.txt", "Another long name of a book.epub", "readme.txt",
        "Third book with a name.epub"},
       2},
      {"wrong checksum in a later part only",
       [](Card& card) { card.poke(5, 13, 0); },
       {"Books", "sleep", "The long name of a book to delete.epub", "one.txt", "two.txt",
        "Another long name of a book.epub", "readme.txt", "Third book with a name.epub"},
       8},
      {"leftover without its first part, then short names",
       [](Card& card) { card.freeSlots({3, 6}), renameFile(card, "/one.txt", "/a.txt"), save(card, "/x.bmp"); },
       {"Books", "sleep", "a.txt", "x.bmp", "two.txt", "Another long name of a book.epub", "readme.txt",
        "Third book with a name.epub"},
       8},
      {"only the first part left, then a short name",
       [](Card& card) { card.freeSlots({4, 5, 6}), save(card, "/x.bmp"); },
       {"Books", "sleep", "x.bmp", "one.txt", "two.txt", "Another long name of a book.epub", "readme.txt",
        "Third book with a name.epub"},
       2},
      {"leftover followed by another long name",
       [](Card& card) { card.freeSlots({6, 7, 8}), save(card, "/Any long name.txt"); },
       {"Books", "sleep", "Any long name.txt", "Another long name of a book.epub", "readme.txt",
        "Third book with a name.epub"},
       6},
      {"only the first part left, short names in every free slot",
       [](Card& card) { card.freeSlots({4, 5, 6}), save(card, "/x.bmp"), save(card, "/y.bmp"), save(card, "/z.bmp"); },
       {"Books", "sleep", "x.bmp", "y.bmp", "z.bmp", "one.txt", "two.txt", "Another long name of a book.epub",
        "readme.txt", "Third book with a name.epub"},
       2},
      {"two leftovers, a short name behind each",
       [](Card& card) { card.freeSlots({6, 12}), save(card, "/x.bmp"), save(card, "/y.bmp"); },
       {"Books", "sleep", "x.bmp", "one.txt", "two.txt", "y.bmp", "readme.txt", "Third book with a name.epub"},
       2},
  };
  return all;
}

Card laidOut(int index) {
  Card card = base();
  layouts()[index].make(card);
  return card;
}

TEST(SdFatNames, ListsEveryLayout) {
  ASSERT_EQ(layouts().size(), 13u);
  for (const Layout& layout : layouts()) {
    SCOPED_TRACE(layout.name);
    Card card = base();
    layout.make(card);
    card.writes = 0;
    List expected = layout.names;
    EXPECT_EQ(card.raw().files, int(expected.size()));
    if (!PATCHED) expected.resize(layout.before);
    EXPECT_EQ(list(card), expected);
    EXPECT_EQ(card.writes, 0);
  }
}

TEST(SdFatNames, OpensListedNamesWithoutAWrite) {
  for (const Layout& layout : layouts()) {
    SCOPED_TRACE(layout.name);
    Card card = base();
    layout.make(card);
    card.writes = 0;
    for (const std::string& name : list(card)) {
      // SdFat lists a long name by the checksum of its first part, but opens it only if all parts agree.
      const bool damaged = &layout == &layouts()[7] && "/" + name == FIRST;
      EXPECT_EQ(opens(card, "/" + name), !damaged) << name;
    }
    EXPECT_EQ(card.writes, 0);
  }
}

TEST(SdFatNames, SavesAgainUnderTheLeftoverName) {
  Card card = laidOut(2);
  EXPECT_FALSE(opens(card, FIRST));
  EXPECT_EQ(save(card, FIRST, 900), PATCHED);
  EXPECT_EQ(opens(card, FIRST), PATCHED);
  EXPECT_EQ(list(card).size(), PATCHED ? 9u : 2u);
  // A download saves NAME.part and renames it.
  card = laidOut(2);
  EXPECT_TRUE(save(card, FIRST + ".part", 900));
  EXPECT_EQ(renameFile(card, FIRST + ".part", FIRST), PATCHED);
  EXPECT_EQ(opens(card, FIRST), PATCHED);
}

// The leftover name is the last entry of the folder, so the same name lands directly behind it.
TEST(SdFatNames, OpensANameSavedDirectlyBehindItsLeftover) {
  for (const std::string name : {"/One part.txt", "/A name in 2 parts.epub", "/Third book with a name.epub"}) {
    SCOPED_TRACE(name);
    Card card = base();
    if (name != THIRD) ASSERT_TRUE(removeFile(card, THIRD) && save(card, name));
    Card whole = card;
    whole.writes = 0;
    ASSERT_TRUE(removeFile(whole, name));
    card.writes = 0, card.cut = whole.writes - 1;
    removeFile(card, name);
    card.cut = -1;
    ASSERT_GT(card.raw().orphans, 0);
    ASSERT_EQ(list(card).size(), 7u);

    EXPECT_TRUE(save(card, name, 900));
    EXPECT_EQ(list(card).size(), 8u);
    EXPECT_EQ(opens(card, name), RESTARTS);
    EXPECT_TRUE(save(card, name, 5));
    EXPECT_EQ(list(card).size(), RESTARTS ? 8u : 9u);  // a second file with the same name
    EXPECT_TRUE(removeFile(card, name));
    EXPECT_FALSE(removeFile(card, name));
    EXPECT_EQ(list(card).size(), RESTARTS ? 7u : 8u);  // the first file can no longer be reached
    card.expectSoundFat();
  }
}

TEST(SdFatNames, FindsNamesWithAsManyPartsAsTheLeftover) {
  Card card = laidOut(9);
  EXPECT_TRUE(opens(card, "/x.bmp"));
  EXPECT_TRUE(opens(card, "/one.txt"));
  EXPECT_EQ(opens(card, SECOND), PATCHED);
  EXPECT_EQ(opens(card, THIRD), PATCHED);
  EXPECT_EQ(save(card, "/Brand new book with name 3p.epub", 9), PATCHED);
  EXPECT_TRUE(save(card, "/New 2 part name.epub", 9));
  EXPECT_FALSE(opens(card, "/No file with 3 parts in it.epub"));
}

// The lookup reads the short entry again. Here that entry is the first of a cluster (slot 16).
TEST(SdFatNames, GoesOnAcrossAClusterBorder) {
  Card card = base();
  const std::string name = "/A name in 2 parts.epub";
  ASSERT_TRUE(removeFile(card, THIRD) && save(card, name) && save(card, "/behind.txt"));
  ASSERT_EQ(card.slots().size(), 18u);
  card.freeSlots({16});
  ASSERT_TRUE(save(card, "/x.bmp"));
  EXPECT_FALSE(opens(card, name));
  EXPECT_TRUE(opens(card, "/x.bmp"));
  EXPECT_EQ(opens(card, "/Any 2 part name.epub"), false);
  EXPECT_EQ(save(card, name, 900), PATCHED);
  EXPECT_EQ(opens(card, name), PATCHED);
  EXPECT_TRUE(opens(card, "/behind.txt"));
  EXPECT_EQ(list(card).size(), PATCHED ? 10u : 7u);
}

TEST(SdFatNames, DeletesAFolderWithALeftoverName) {
  Card card = base();
  const std::string name = "/C/long file name one.bin";
  ASSERT_TRUE(makeFolder(card, "/C") && save(card, name) && save(card, "/C/a.bin") && save(card, "/C/b.bin"));
  Card whole = card;
  whole.writes = 0;
  ASSERT_TRUE(removeFile(whole, name));
  card.writes = 0, card.cut = whole.writes - 1;
  removeFile(card, name);
  card.cut = -1;
  EXPECT_EQ(list(card, "/C"), (List{"a.bin", "b.bin"}));
  ASSERT_TRUE(save(card, "/C/z.bin"));
  EXPECT_EQ(list(card, "/C"), PATCHED ? (List{"z.bin", "a.bin", "b.bin"}) : List{});
  EXPECT_EQ(removeFolder(card, "/C"), PATCHED);
  EXPECT_EQ(opens(card, "/C"), !PATCHED);
}

// Every cut point of each operation: all writes after it are lost, then a short name is saved.
TEST(SdFatNames, ListsEverythingAfterEachCut) {
  struct Operation {
    const char* name;
    std::function<bool(Card&)> run;
    long writes;
    std::vector<long> leftovers;  // cuts that leave a long name without its file
  };
  const auto upload = [](const std::string& path) {
    return [path](Card& card) { return save(card, path + ".part", 900) && renameFile(card, path + ".part", path); };
  };
  const std::vector<Operation> operations = {
      {"delete a long name", [](Card& card) { return removeFile(card, FIRST); }, 4, {3}},
      {"delete a short name", [](Card& card) { return removeFile(card, "/one.txt"); }, 3, {}},
      {"rename a long name",
       [](Card& card) { return renameFile(card, FIRST, "/New name for this same book.epub"); },
       5,
       {1, 4}},
      {"move a long name", [](Card& card) { return renameFile(card, FIRST, "/Books" + FIRST); }, 5, {4}},
      {"set cover",
       [](Card& card) { return save(card, "/sleep.bmp.tmp", 900) && renameFile(card, "/sleep.bmp.tmp", "/sleep.bmp"); },
       10,
       {1, 9}},
      {"upload a short name", upload("/qaprobe.bmp"), 10, {1, 9}},
      {"upload a long name", upload("/qa-long-name-probe.bmp"), 11, {1, 8, 10}},
      {"create a long name", [](Card& card) { return save(card, "/qa-long-name-probe.bmp", 900); }, 7, {1}},
  };
  const Card start = base();
  for (const Operation& operation : operations) {
    SCOPED_TRACE(operation.name);
    Card whole = start;
    EXPECT_TRUE(operation.run(whole));
    EXPECT_EQ(whole.writes, operation.writes);
    EXPECT_EQ(whole.raw().orphans, 0);
    std::vector<long> leftovers, incomplete;
    for (long cut = 0; cut <= whole.writes; cut++) {
      Card card = start;
      card.cut = cut;
      operation.run(card);
      card.cut = -1;
      if (card.raw().orphans) leftovers.push_back(cut);
      save(card, "/x.bmp");
      if (int(list(card).size()) != card.raw().files) incomplete.push_back(cut);
    }
    EXPECT_EQ(leftovers, operation.leftovers);
    EXPECT_EQ(incomplete, PATCHED ? std::vector<long>{} : operation.leftovers);
  }
}

// 6 x 700 complete operations. No operation leaves a long name behind, each list is whole, and
// both builds write the same sectors in the same order.
TEST(SdFatNames, CompleteOperationsOnACleanCardWriteTheSameSectors) {
  const std::vector<std::string> names = {"sleep.bmp",
                                          "sleep.bmp.tmp",
                                          "sleep.bmp.bak",
                                          "Sleep2.BMP",
                                          "a.txt",
                                          "B.TXT",
                                          "MixEd.txt",
                                          "one two.txt",
                                          ".hidden",
                                          ".a",
                                          "x.y.z",
                                          "name.epub",
                                          "name.epub.part",
                                          "A very long book name - Author.epub",
                                          "A very long book name - Author.epub.part",
                                          "A very long book nam2 - Author.epub",
                                          "한국어 책 이름.epub",
                                          "한글.txt",
                                          "ABCDEFGH.TXT",
                                          "ABCDEFGHI.TXT",
                                          "exactly13.epu",
                                          "exactly 26 letters abcd.tx",
                                          "NoExt",
                                          std::string(100, 'x') + ".txt"};
  const std::vector<std::string> folders = {"", "", "/Books", "/sleep/sub"};
  uint64_t trace = 0;
  int applied = 0;
  for (uint32_t seed = 0; seed < 6; seed++) {
    std::mt19937 random(seed);
    const auto pick = [&](const std::vector<std::string>& from) { return from[random() % from.size()]; };
    Card card = base();
    for (int step = 0; step < 700; step++) {
      const std::string folder = pick(folders), path = folder + "/" + pick(names);
      const std::string target = pick({"", folder, "/Books"}) + "/" + pick(names);
      const uint32_t kind = random() % 14;
      if (kind < 4) {
        const int sizes[] = {0, 5, 900};
        applied += save(card, path, sizes[random() % 3]);
      } else if (kind < 7) {
        applied += removeFile(card, path);
      } else if (kind < 10) {
        applied += renameFile(card, path, target);
      } else if (kind == 10) {
        applied += makeFolder(card, "/sleep/sub");
      } else if (kind == 11) {
        applied += makeFolder(card, path);
      } else if (kind == 12) {
        applied += mount(card).rmdir(path.c_str());
      } else {
        applied += removeFolder(card, path);
      }
      const Card::Folder root = card.raw();
      ASSERT_EQ(root.orphans, 0) << seed << " " << step << " " << path << " " << target;
      ASSERT_EQ(int(list(card).size()), root.files) << seed << " " << step;
      ASSERT_GE(root.folders.size(), 2u);
      const char* const parents[] = {"/Books", "/sleep"};
      for (int i = 0; i < 2; i++) {
        if (!opens(card, parents[i])) continue;
        const Card::Folder inside = card.raw(root.folders[i]);
        ASSERT_EQ(inside.orphans, 0);
        ASSERT_EQ(int(list(card, parents[i]).size()), inside.files) << seed << " " << step << parents[i];
      }
    }
    card.expectSoundFat();
    trace = trace * 31 + card.trace;
  }
  EXPECT_GT(applied, 1000);
  EXPECT_EQ(trace, 3361392214750575362u);
}
}  // namespace
