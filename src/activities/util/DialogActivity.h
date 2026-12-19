#pragma once
#include <xp_dialog.h>

#include "activities/Activity.h"

// Native parents own the launch strings until the synchronous Rust push returns.
class DialogActivity {
 public:
  virtual ~DialogActivity() = default;
  virtual XpDialogLaunch launch() const = 0;
};
