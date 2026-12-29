#define S(x) #x
constexpr unsigned len(const char* p) {
  unsigned n = 0;
  while (p[n]) ++n;
  return n;
}
constexpr unsigned k = len(S(alphabet));
unsigned g() { return k; }
