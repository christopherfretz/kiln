// [expr.const], [class.mem.general]/6: constant evaluations that start inside
// a class, or in a default member initializer or a noexcept-specifier of one
// it points to, while pointers lead back to it. Each sees the complete types
// (sizes, members, mutable members), and so does what comes after.
//@ std: c++20
//@ expect: run
//@ stdout: 3248 17 21 33 41 80
extern "C" int printf(const char *, ...);
struct Inner;
struct Outer;
constexpr int measure(const Inner *);
struct Inner {
  Outer *up = nullptr;
  mutable int hits = 1;
  long pad = 0;
  constexpr Inner() {}
};
template <class T> struct Lazy {
  T *next = nullptr;
  Lazy (*row)[2] = nullptr;
  mutable int hits = sizeof(T[2]) == 48 ? 3 : -1;
  T t;
  static constexpr int deep = sizeof(T[3]) + alignof(T);
  constexpr Lazy() noexcept(sizeof(T) == 24) {}
  constexpr int look(const T *p) const { return p ? p->hits + int(sizeof(*p)) : 0; }
  constexpr long far(const T *p) const { return &p[1] - &p[0] + (p + 1 == &p[1]); }
};
struct Outer {
  Lazy<Inner> *lazy = nullptr;
  Inner *in = nullptr;
  static_assert(sizeof(Inner[2]) == 48);
  static constexpr Inner one{};
  static_assert((&one)->pad == 0);
  static constexpr int twice() noexcept(Lazy<Inner>::deep > 0) { return 2; }
  static_assert(sizeof(Lazy<Inner>[2]) == 2 * sizeof(Lazy<Inner>));
  int v = Lazy<Inner>{}.t.pad == 0 ? int(sizeof(Lazy<Inner>)) : -1;
  mutable int hits = noexcept(Lazy<Inner>{}) ? 7 : 8;
  constexpr int sum() const {
    Lazy<Inner> a[2];
    Inner b[2];
    Outer *none = a[1].t.up;
    return a[1].hits + b[1].hits + a[0].look(&b[0]) + int(a[0].far(b)) + (none == nullptr);
  }
};
constexpr Outer o[2] = {};
constexpr int s = o[1].sum() * 100 + o[1].v;
constexpr Inner in2[2] = {};
constexpr Lazy<Inner> lz[2] = {};
int main() {
  o[1].hits += 10;
  in2[1].hits += 20;
  lz[1].hits += 30;
  lz[1].t.hits += 40;
  printf("%d %d %d %d %d %d\n", s, o[1].hits, in2[1].hits, lz[1].hits, lz[1].t.hits, Lazy<Inner>::deep);
}
