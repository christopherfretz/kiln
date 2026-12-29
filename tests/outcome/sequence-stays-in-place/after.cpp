namespace neu {
namespace info {
extern const unsigned short Table[256];
enum { Digit = 1, Letter = 2 };
}
}
namespace old {
inline bool isAscii(char c) { return static_cast<unsigned char>(c) <= 127; }
}
namespace neu {
inline bool isAscii(unsigned char c) { return c <= 127; }
inline bool isAscii(long c) { return 0 <= c && c <= 127; }
}
namespace old {
__attribute__((pure)) inline bool isDigit(unsigned char c) {
  using namespace ::neu::info;
  return (Table[c] & (Digit)) != 0;
}
}
namespace neu {
}
namespace old {
__attribute__((pure)) inline bool isLetter(unsigned char c) {
  using namespace ::neu::info;
  return (Table[c] & (Letter)) != 0;
}
}
namespace neu {
__attribute__((pure)) inline bool isWord(unsigned char c) {
  return (::old::isDigit(c) || ::old::isLetter(c)) && ::old::isAscii(static_cast<char>(c));
}
__attribute__((pure)) inline bool isName(unsigned char c) { return ::neu::isWord(c) || c == '_'; }
}
bool a(unsigned char c) { return neu::isName(c); }
bool b(unsigned char c) { return old::isDigit(c); }
bool c(unsigned char c) { return neu::isWord(c) || old::isLetter(c); }
