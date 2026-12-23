// How often begin-expr, end-expr and the iterator's copy/destructor run at RUN TIME.
extern "C" int printf(const char *, ...);
int nb, ne, nd;
struct It {
  const int *p; bool live = true;
  constexpr It(const int *q) : p(q) {}
  constexpr It(const It &o) : p(o.p) {}
  constexpr ~It() { if (!__builtin_is_constant_evaluated()) ++nd; }
  constexpr int operator*() const { return *p; }
  constexpr It &operator++() { ++p; return *this; }
  constexpr It operator+(long n) const { return It(p + n); }
  constexpr long operator-(const It &o) const { return p - o.p; }
  constexpr bool operator!=(const It &o) const { return p != o.p; }
};
struct R {
  int d[2];
  constexpr It begin() const { if (!__builtin_is_constant_evaluated()) ++nb; return It(d); }
  constexpr It end() const { if (!__builtin_is_constant_evaluated()) ++ne; return It(d + 2); }
};
constexpr R gr{{3, 4}};
int rt() { R p{{1, 2}}; int r = 0; template for (auto v : p) { r += v; } return r; }
int ct() { int r = 0; template for (constexpr int v : gr) { r += v; } return r; }
int main() {
  int a = rt(); printf("auto:      sum=%d begin=%d end=%d dtor=%d\n", a, nb, ne, nd); nb = ne = nd = 0;
  int b = ct(); printf("constexpr: sum=%d begin=%d end=%d dtor=%d\n", b, nb, ne, nd);
}
