// [temp.res.general], [over.match.ctor] (WP-4864, WP-4887):
// Re-resolving a non-dependent direct-, copy-, or list-initialization or call
// inside a template body must re-analyze each shared non-dependent operand as
// written rather than on its already-converted value from template definition
// time. Otherwise, e.g., `Res(0, rm())` in a red-black tree class template
// hands an already-converted `N*` to overload resolution during instantiation
// and picks the constrained forwarding constructor template `P(U1&&, U2&&)`
// instead of the non-template `P(const T1&, const T2&)`.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 1 1 1 1 1 1 2
//@ stdout: 1 1 1 1 1 1 1 1 2
extern "C" int printf(const char *, ...);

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

  int direct_temp() {
    typedef P<N *, N *> Res;
    return Res(0, rm()).which;
  }
  int direct_var() {
    typedef P<N *, N *> Res;
    Res v(0, rm());
    return v.which;
  }
  int direct_list_temp() {
    typedef P<N *, N *> Res;
    return Res{0, rm()}.which;
  }
  int direct_list_var() {
    typedef P<N *, N *> Res;
    Res v{0, rm()};
    return v.which;
  }
  int copy_list_var() {
    typedef P<N *, N *> Res;
    Res v = {0, rm()};
    return v.which;
  }
  P<N *, N *> copy_list_ret() { return {0, rm()}; }
  int template_ctor_still_wins() {
    typedef P<N *, N *> Res;
    return Res(rm(), rm()).which;
  }
};

struct Box {
  int which;
  Box(const double &, const int &) : which(1) {}
  template <class U1, class U2>
    requires __is_same(U1, const double &)
  Box(U1 &&, U2 &&) : which(2) {}
};

struct From {
  operator double() const { return 3.0; }
};
From gfr;

struct Wrap {
  int x;
  Wrap(int v) : x(v) {}
};

struct WrapBox {
  int which;
  WrapBox(const Wrap &, const int &) : which(1) {}
  template <class U1, class U2>
    requires __is_same(U1, const Wrap &)
  WrapBox(U1 &&, U2 &&) : which(2) {}
};

struct CopyOne {
  int which;
  CopyOne(double) : which(1) {}
  template <class U>
    requires __is_same(U, double)
  CopyOne(U &&) : which(2) {}
};

int pick(const double &, const int &, int) { return 1; }
template <class U1, class U2>
  requires __is_same(U1, const double &)
int pick(U1 &&, U2 &&, int) {
  return 2;
}

template <int K> struct InitForms {
  int run() {
    int x = 5;
    Box a(1, x);
    Box b{1, x};
    Box c = {1, x};
    Box d(gfr, x);
    Box e{gfr, x};
    WrapBox w(42, x);
    CopyOne co = 1;
    int g = pick(1, x, K);
    const double cd = 1.5;
    Box pos(cd, x);
    printf("%d %d %d %d %d %d %d %d %d\n", a.which, b.which, c.which, d.which,
           e.which, w.which, co.which, g, pos.which);
    return 0;
  }
};

int main() {
  Tree<int> t;
  printf("%d %d %d %d %d %d %d\n", t.direct_temp(), t.direct_var(),
         t.direct_list_temp(), t.direct_list_var(), t.copy_list_var(),
         t.copy_list_ret().which, t.template_ctor_still_wins());
  InitForms<7>().run();
  return 0;
}
