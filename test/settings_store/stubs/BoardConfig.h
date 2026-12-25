#pragma once
namespace store_test {
inline bool hasHome = false;
}  // namespace store_test
namespace BoardConfig {
enum class Board { XteinkX4, XteinkX3, XteinkX3Uc8279 };
enum class InputStyle { DigitalConfirmPowerHold, Other };
inline struct {
  Board board = Board::XteinkX4;
  InputStyle inputStyle = InputStyle::Other;
} ACTIVE;
inline bool hasHomeKey() { return store_test::hasHome; }
inline bool hasHorizontalKeys() { return true; }
inline bool isEegoA4() { return false; }
inline bool isX4Pro() { return false; }
}  // namespace BoardConfig
