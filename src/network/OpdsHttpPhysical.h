#pragma once

#include <xp_http_transfer.h>

// One exclusive caller-owned block. The client returned by init is the
// handle for these leaves and for the existing synchronous HTTP leaves.
struct XpOpdsHttp {
  void* (*init)(void* block, size_t bytes, const XpHttpLeaves** leaves);
  void (*destroy)(void* client);
  // Arm before a probe. Disarming lends the answer until the next probe.
  XpHttpBytes (*challenge)(void* client, bool arm);
  // Start at zero once per response. All spans expire at close.
  bool (*at)(void* client, size_t index, XpHttpBytes* name, XpHttpBytes* value);
  void (*close)(void* client);
  // The HalFile that a download through this client writes.
  void* (*file)(void* client);
};

extern "C" const XpOpdsHttp XP_OPDS_HTTP;
