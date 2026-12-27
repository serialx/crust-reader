#pragma once

#include <CrossPointState.h>
#include <HalStorage.h>

#include <stdexcept>
#include <utility>

// Capture the real wire bytes on an isolated fake card. Diagnostics and
// file operations of this inspection never enter the caller's trace.
inline std::string stateSnapshot() {
  auto files = std::exchange(store_test::files, {});
  auto io = std::exchange(store_test::io, {});
  if (!APP_STATE.saveToFile()) throw std::runtime_error("state snapshot failed");
  std::string bytes = store_test::files[CrossPointState::getFilePath()];
  store_test::files = std::move(files);
  store_test::io = std::move(io);
  return bytes;
}
