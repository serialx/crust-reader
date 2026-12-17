#pragma once
#include <arpa/inet.h>
#include <sys/ioctl.h>
#include <unistd.h>

#include "Client.h"

// Preserve the original host, port, SNI and Host header. Never resolve or dial them.
inline uint16_t loopbackPort;
class WiFiClient final : public Client {
  int fd = -1;

 public:
  ~WiFiClient() override { stop(); }
  void setConnectionTimeout(uint32_t) {}
  int connect(IPAddress, uint16_t) override { return 0; }
  int connect(const char*, uint16_t) override {
    stop();
    fd = socket(AF_INET, SOCK_STREAM, 0);
    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_port = htons(loopbackPort);
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    return fd >= 0 && ::connect(fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) == 0;
  }
  size_t write(uint8_t b) override { return write(&b, 1); }
  size_t write(const uint8_t* data, size_t n) override {
    auto sent = send(fd, data, n, 0);
    return sent < 0 ? 0 : sent;
  }
  int available() override {
    int bytes = 0;
    return ioctl(fd, FIONREAD, &bytes) == 0 ? bytes : 0;
  }
  int read(uint8_t* data, size_t size) override { return recv(fd, data, size, MSG_DONTWAIT); }
  int read() override {
    uint8_t b;
    return read(&b, 1) == 1 ? b : -1;
  }
  int peek() override {
    uint8_t b;
    return recv(fd, &b, 1, MSG_PEEK | MSG_DONTWAIT) == 1 ? b : -1;
  }
  void flush() override {}
  void stop() override {
    if (fd >= 0) close(fd);
    fd = -1;
  }
  uint8_t connected() override {
    uint8_t b;
    int n = recv(fd, &b, 1, MSG_PEEK | MSG_DONTWAIT);
    return n > 0 || (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK));
  }
  operator bool() override { return connected(); }
};
