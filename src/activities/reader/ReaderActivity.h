#pragma once

// Compatibility interface for the legacy activity table. All book sessions
// now handle remote turns directly in the Rust application.
class ReaderActivity {
 public:
  virtual bool inputOverPage() const = 0;
  virtual bool pageTurn(bool forward) = 0;
  virtual bool skipPages(int amount) = 0;
};
