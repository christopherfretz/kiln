// A class with an anonymous struct whose member cannot be copied is usable as
// long as nothing copies it: objects, references, bases, members, arrays,
// captures by reference, and a defaulted copy that is never called (WP-6272).
//@ std: c++20
//@ args: -Wno-defaulted-function-deleted
//@ skip(gcc): g++ allows no member with a constructor in an anonymous struct
//@ expect: run
//@ stdout: ok 14
struct N { N() = default; N(const N &) = delete; N &operator=(const N &) = delete; int i = 1; };
struct H { struct { N n; }; };
struct HU { union { N n; int j; }; HU() : n() {} };
struct HN { struct { struct { N n; }; int k; }; };
struct HD { struct { N n; }; HD() = default; HD(const HD &) = default; HD &operator=(const HD &) = default; };
struct HM { struct { N n; }; HM() = default; HM(HM &&) = default; HM &operator=(HM &&) = default; };
template <class T> struct HT { struct { T n; }; HT() = default; HT(const HT &) = default; };
template <class T> struct HI { struct { T n; }; };
struct C { struct { const int c = 1; }; };
struct R { static inline int z; struct { int &r = z; }; };
struct D : H { int k; };
struct M { H h; H a[2]; };
struct V { virtual ~V(); struct { N n; }; }; V::~V() = default;
struct VB : virtual H { int q; };
H h; HU hu; HN hn; HD hd; HM hm; HT<N> ht; HI<N> hi; C c; R r; D d; M m; V v; VB vb;
extern "C" int printf(const char *, ...);
template <class T> int use(const T &) { return 1; }
int main() {
  auto l = [&h = h] { return h.n.i; };
  H *p = new H;
  int s = use(*p) + use(hu) + use(hn) + use(hd) + use(hm) + use(ht) + use(hi) + use(c) + use(r) + use(d) + use(m) + use(v) + use(vb) + l();
  delete p;
  printf("ok %d\n", s);
}
