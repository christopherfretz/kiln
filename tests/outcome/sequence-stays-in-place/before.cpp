namespace old {
namespace info {
extern const unsigned short Table[256];
enum { Digit = 1, Letter = 2 };
}
inline bool isAscii(char c) { return static_cast<unsigned char>(c) <= 127; }
inline bool isAscii(unsigned char c) { return c <= 127; }
inline bool isAscii(long c) { return 0 <= c && c <= 127; }
__attribute__((pure)) inline bool isDigit(unsigned char c) {
  using namespace info;
  return (Table[c] & (Digit)) != 0;
}
__attribute__((pure)) inline bool isLetter(unsigned char c) {
  using namespace info;
  return (Table[c] & (Letter)) != 0;
}
__attribute__((pure)) inline bool isWord(unsigned char c) {
  return (isDigit(c) || isLetter(c)) && isAscii(static_cast<char>(c));
}
__attribute__((pure)) inline bool isName(unsigned char c) { return isWord(c) || c == '_'; }
}
bool a(unsigned char c) { return old::isName(c); }
bool b(unsigned char c) { return old::isDigit(c); }
bool c(unsigned char c) { return old::isWord(c) || old::isLetter(c); }
