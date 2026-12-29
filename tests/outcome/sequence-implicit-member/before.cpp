namespace old {
struct Part {
  Part() {}
  Part(const Part &) {}
};
struct Text {
  Text(char c) : first(c) {}
  char first;
  Part part;
};
inline bool isDigit(unsigned char c) { return c < 58; }
inline bool isDigit(Text t) { return t.first < 58; }
inline bool isName(unsigned char c) { return isDigit(c) || c == '_'; }
inline Text twice(const Text &t) {
  Text copy(t);
  return copy;
}
}
bool use(unsigned char c) { return old::isName(c) && old::isDigit(old::twice('a')); }
