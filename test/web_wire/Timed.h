// Scripted select and send for the unmodified NetworkClient retry loop.
int _lastWriteTimeout = 5000, _timeout = 5000;
int fd() const { return connected() ? 1 : -1; }
int setSocketOption(int, char*, size_t) { return 0; }
int scriptedSelect(int, fd_set*, fd_set* ready, fd_set*, timeval* timeout) {
  if (p->quota || p->mode == 'E') return 1;
  if (p->mode == 'S') {
    p->quota = SIZE_MAX;
    return 1;
  }
  if (p->mode == 'B') p->quota = SIZE_MAX;
  delay(timeout->tv_usec / 1000);
  FD_ZERO(ready);
  return 0;
}
int scriptedSend(int, void* data, size_t n, int) {
  if (!p->quota) {
    errno = EPIPE;
    return -1;
  }
  n = std::min(n, p->quota);
  p->output.append(static_cast<char*>(data), n);
  p->quota -= n;
  return n;
}
String readStringUntil(char delimiter) {
  String out;
  for (;;) {
    const uint32_t start = now;
    while (!available() && now - start < getTimeout()) delay(1);
    if (now - start >= getTimeout()) return out;
    int c = read();
    if (c == delimiter) return out;
    out += char(c);
  }
}
