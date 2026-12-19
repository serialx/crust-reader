#include "DetailsLaunch.h"

#include <Memory.h>

#include <string>

#include "DetailsActivity.h"

namespace {
// The temporary cover the X3 details page may adopt. DetailsActivity keeps a
// pointer to it, so it outlives the page.
std::string detailCover;

std::string owned(XpAppText t) { return std::string(reinterpret_cast<const char*>(t.data), t.len); }
}  // namespace

std::unique_ptr<Activity> createDetails(GfxRenderer& renderer, MappedInputManager& input,
                                        const XpAppDetailsLaunch& launch) {
  DetailsSpec spec;
  spec.header = owned(launch.header);
  spec.title = owned(launch.title);
  spec.author = owned(launch.author);
  spec.source = owned(launch.source);
  spec.metadata = owned(launch.metadata);
  spec.showCover = launch.show_cover != 0;
  spec.coverPath = owned(launch.cover);
  spec.status = owned(launch.status);
  spec.copies = owned(launch.copies);
  spec.holds = owned(launch.holds);
  spec.descriptionHeading = owned(launch.heading);
  spec.description = owned(launch.description);
  spec.descriptionHtml = launch.description_html != 0;
  spec.actionLabel = owned(launch.action);
  std::string cover = launch.temporary_cover ? spec.coverPath : std::string();
  auto details = makeUniqueNoThrow<DetailsActivity>(renderer, input, std::move(spec));
  if (!details) return nullptr;
  if (!launch.temporary_cover) return details;
  detailCover = std::move(cover);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (!detailCover.empty()) details->useTemporaryCover(detailCover);
#endif
  return details;
}

bool takeDetailsCover() {
  const bool taken = detailCover.empty();
  std::string().swap(detailCover);
  return taken;
}
