#pragma once
#include <cstdint>
#include <functional>
#include <string>
#include <utility>
#include <vector>
namespace loopback {
using Headers = std::vector<std::pair<std::string, std::string>>;
using Sink = std::function<bool(const uint8_t*, size_t)>;
int request(const std::string& url, const Headers& headers, const char* method, const uint8_t* data, size_t length,
            const Sink& sink, bool& complete);
}  // namespace loopback
