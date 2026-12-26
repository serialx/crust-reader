bool directoryEntryLess(const char* lhs, const char* rhs) {
  const bool leftDir = lhs[strlen(lhs) - 1] == '/';
  const bool rightDir = rhs[strlen(rhs) - 1] == '/';
  return leftDir != rightDir ? leftDir : naturalLess(lhs, rhs);
}
