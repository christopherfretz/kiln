// A string passed as `size({Str("...")})` was freed twice (WP-6319).
//@ expect: run
//@ std: c++17
//@ stdout: 46
//@ stdout: 46
extern "C" int printf(const char *, ...);
struct Str {
  char *p;
  unsigned n;
  Str(const char *s) : n(0) {
    while (s[n]) ++n;
    p = new char[n + 1];
    for (unsigned i = 0; i <= n; ++i) p[i] = s[i];
  }
  Str(const Str &o) : Str(o.p) {}
  Str(Str &&o) : p(o.p), n(o.n) { o.p = nullptr; }
  ~Str() { delete[] p; }
};
static unsigned size(Str s) { return s.n; }
int main() {
  printf("%u\n", size({Str("a string that is long enough to be on the heap")}));
  printf("%u\n", size({(Str{"a string that is long enough to be on the heap"})}));
}
