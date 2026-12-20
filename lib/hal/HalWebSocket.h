#pragma once
#include <stddef.h>
#include <stdint.h>

// All descriptors belong to the calling loop task. Buffers are borrowed until return.
// Nonnegative results are descriptors, predicates or byte counts. A zero-length
// datagram is valid. Peer fields are opaque IPv4 address and port in network order.
struct HalWebPeer {
  uint32_t address;
  uint16_t port;
};
enum class HalWebError : int { Failed = -1, Again = -2, Disconnected = -3 };

extern "C" {
int hal_web_listen(uint16_t port);
int hal_web_accept(int listener, bool noDelay);
int hal_web_no_delay(int fd, bool enabled);
int hal_web_connected(int fd);
int hal_web_readable(int fd, uint32_t timeoutMs);
int hal_web_available(int fd);
int hal_web_receive(int fd, uint8_t* data, size_t size, uint32_t timeoutMs);
int hal_web_send(int fd, const uint8_t* data, size_t size, uint32_t timeoutMs);
int hal_web_udp(uint16_t port);
int hal_web_receive_from(int fd, uint8_t* data, size_t size, HalWebPeer* peer);
int hal_web_send_to(int fd, const uint8_t* data, size_t size, const HalWebPeer* peer);
bool hal_web_copy_file(int fd, const char* path);
int hal_web_shutdown(int fd);
int hal_web_close(int fd);
}
