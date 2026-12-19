#pragma once
// The one native details page opened from Rust (XP_APP_DETAILS). The launch
// struct is XpAppDetailsLaunch in xp_app.h, mirrored by abi::DetailsLaunch.
#include <xp_app.h>

#include <memory>

class Activity;
class GfxRenderer;
class MappedInputManager;

std::unique_ptr<Activity> createDetails(GfxRenderer& renderer, MappedInputManager& input,
                                        const XpAppDetailsLaunch& launch);

// True when the last temporary cover was taken by its page (or there was
// none); forgets it either way.
bool takeDetailsCover();
