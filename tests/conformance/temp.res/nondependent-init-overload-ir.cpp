// [temp.res.general], [over.match.ctor] (WP-4864, WP-4887):
// A non-dependent direct-initialization in a class-template member body
// (`Res(0, rm())`) must select and call the non-template constructor
// `P(const T1&, const T2&)` rather than re-resolving on the already-converted
// `N*` operand and calling the constrained forwarding constructor template
// `P<const N*&, N*&>(U1&&, U2&&)`.
//@ expect: ir
//@ std: c++20
template <class T1, class T2> struct P {
  int which;
  P(const T1 &, const T2 &) : which(1) {}
  template <class U1, class U2>
    requires(__is_constructible(T1, U1) && __is_constructible(T2, U2))
  P(U1 &&, U2 &&) : which(2) {}
};

struct N {};

template <class T> struct Tree {
  N *r = nullptr;
  N *&rm() { return r; }
  int f() {
    typedef P<N *, N *> Res;
    return Res(0, rm()).which;
  }
};

int entry(Tree<int> &t) { return t.f(); }
