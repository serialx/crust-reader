#include "HalWebSocket.h"

#include <errno.h>
#include <fcntl.h>
#include <lwip/sockets.h>

namespace {
constexpr int FAILED = static_cast<int>(HalWebError::Failed);
constexpr int AGAIN = static_cast<int>(HalWebError::Again);
constexpr int DISCONNECTED = static_cast<int>(HalWebError::Disconnected);
constexpr int BACKLOG = 4;

int socketError() {
  switch (errno) {
    case EWOULDBLOCK:
      return AGAIN;
    case ENOTCONN:
    case EPIPE:
    case ECONNRESET:
    case ECONNREFUSED:
    case ECONNABORTED:
      return DISCONNECTED;
    default:
      return FAILED;
  }
}

int discard(int fd) {
  lwip_close(fd);
  return FAILED;
}

int waitFor(int fd, bool write, uint32_t timeoutMs) {
  if (fd < 0 || fd >= LWIP_SELECT_MAXNFDS) return FAILED;
  fd_set set;
  FD_ZERO(&set);
  FD_SET(fd, &set);
  timeval tv{};
  tv.tv_sec = timeoutMs / 1000;
  tv.tv_usec = (timeoutMs % 1000) * 1000;
  int n = lwip_select(fd + 1, write ? nullptr : &set, write ? &set : nullptr, nullptr, &tv);
  return n < 0 ? FAILED : n;
}
}  // namespace

int hal_web_listen(uint16_t port) {
#if CONFIG_LWIP_IPV6
  sockaddr_in6 addr{};
  addr.sin6_family = AF_INET6;
  addr.sin6_port = htons(port);
  int fd = lwip_socket(AF_INET6, SOCK_STREAM, 0);
#else
  sockaddr_in addr{};
  addr.sin_family = AF_INET;
  addr.sin_port = htons(port);
  int fd = lwip_socket(AF_INET, SOCK_STREAM, 0);
#endif
  if (fd < 0) return FAILED;
  int enable = 1;
  if (lwip_setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &enable, sizeof(enable)) < 0 ||
      lwip_bind(fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) < 0 || lwip_listen(fd, BACKLOG) < 0 ||
      lwip_fcntl(fd, F_SETFL, O_NONBLOCK) < 0)
    return discard(fd);
  return fd;
}

int hal_web_no_delay(int fd, bool enabled) {
  int value = enabled;
  return lwip_setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &value, sizeof(value));
}
int hal_web_accept(int listener, bool noDelay) {
  int fd = lwip_accept(listener, nullptr, nullptr);
  if (fd < 0) return socketError();
  int enable = 1;
  if (lwip_setsockopt(fd, SOL_SOCKET, SO_KEEPALIVE, &enable, sizeof(enable)) < 0 || hal_web_no_delay(fd, noDelay) < 0)
    return discard(fd);
  return fd;
}

int hal_web_connected(int fd) {
  uint8_t b;
  // NetworkClient treats a FIN as connected until an actual read.
  if (lwip_recv(fd, &b, 1, MSG_PEEK | MSG_DONTWAIT) >= 0) return 1;
  if (errno == ENOENT) return 1;
  const int error = socketError();
  if (error == AGAIN) return 1;
  return error == DISCONNECTED ? 0 : FAILED;
}
int hal_web_readable(int fd, uint32_t timeoutMs) { return waitFor(fd, false, timeoutMs); }
int hal_web_available(int fd) {
  int count = 0;
  return lwip_ioctl(fd, FIONREAD, &count) < 0 ? FAILED : count;
}
int hal_web_receive(int fd, uint8_t* data, size_t size, uint32_t timeoutMs) {
  if (!size) return 0;
  if (timeoutMs) {
    int ready = hal_web_readable(fd, timeoutMs);
    if (ready <= 0) return ready ? FAILED : AGAIN;
  }
  int n = lwip_recv(fd, data, size, MSG_DONTWAIT);
  if (n < 0) return socketError();
  return n ? n : DISCONNECTED;
}
int hal_web_send(int fd, const uint8_t* data, size_t size, uint32_t timeoutMs) {
  int ready = waitFor(fd, true, timeoutMs);
  if (ready <= 0) return ready ? FAILED : AGAIN;
  if (!size) return 0;
  int n = lwip_send(fd, data, size, MSG_DONTWAIT);
  return n < 0 ? socketError() : n;
}
int hal_web_udp(uint16_t port) {
  int fd = lwip_socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
  if (fd < 0) return FAILED;
  sockaddr_in addr{};
  addr.sin_family = AF_INET;
  addr.sin_port = htons(port);
  if (lwip_bind(fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) < 0 || lwip_fcntl(fd, F_SETFL, O_NONBLOCK) < 0)
    return discard(fd);
  return fd;
}
int hal_web_receive_from(int fd, uint8_t* data, size_t size, HalWebPeer* peer) {
  sockaddr_in addr{};
  socklen_t len = sizeof(addr);
  int n = lwip_recvfrom(fd, data, size, MSG_DONTWAIT, reinterpret_cast<sockaddr*>(&addr), &len);
  if (n < 0) return socketError();
  *peer = {addr.sin_addr.s_addr, addr.sin_port};
  return n;
}
int hal_web_send_to(int fd, const uint8_t* data, size_t size, const HalWebPeer* peer) {
  sockaddr_in addr{};
  addr.sin_family = AF_INET;
  addr.sin_addr.s_addr = peer->address;
  addr.sin_port = peer->port;
  int n = lwip_sendto(fd, data, size, MSG_DONTWAIT, reinterpret_cast<sockaddr*>(&addr), sizeof(addr));
  return n < 0 ? socketError() : n;
}
int hal_web_shutdown(int fd) { return lwip_shutdown(fd, SHUT_RDWR); }
int hal_web_close(int fd) { return lwip_close(fd); }
