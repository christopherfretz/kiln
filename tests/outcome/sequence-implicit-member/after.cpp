namespace neu {
struct Part {
  Part() {}
  Part(const Part &) {}
};
struct Text {
  Text(char c) : first(c) {}
  char first;
  Part part;
};
}
namespace old {
inline bool isDigit(unsigned char c) { return c < 58; }
}
namespace neu {
inline bool isDigit(Text t) { return t.first < 58; }
inline bool isName(unsigned char c) { return ::old::isDigit(c) || c == '_'; }
inline Text twice(const Text &t) {
  Text copy(t);
  return copy;
}
}
bool use(unsigned char c) { return neu::isName(c) && neu::isDigit(neu::twice('a')); }
