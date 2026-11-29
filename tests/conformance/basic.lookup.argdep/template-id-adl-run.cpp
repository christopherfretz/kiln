//@ expect: run
//@ std: c++23
//@ strict-diags
//@ stdout: 104 102 91 95 13063 8084
// [basic.lookup.argdep]/1-3, [temp.names]/3 (spec/sema-overload.md §2.2,
// WP-3785): when unqualified lookup of a template-id callee finds a class
// member (static, non-static, inherited, using-declared, in a class
// template, or a member operator template), ADL is not performed even when
// an associated namespace holds a strictly better match (`n::*(n::A)` exact
// match vs member `*(int)` via `A::operator int()`). Conversely, an
// unqualified free function or operator template-id (and a P0846 empty
// lookup) performs ADL unless parenthesized or qualified.
#include <cstdio>

namespace n {
struct A {
  int v;
  operator int() const { return v; }
};
template <class T> int h_static(A a) { return 1000 + a.v; }
template <class T> int h_nonstatic(A a) { return 2000 + a.v; }
template <class T> int h_base(A a) { return 3000 + a.v; }
template <class T> int h_using(A a) { return 4000 + a.v; }
template <class T> int h_ct(A a) { return 5000 + a.v; }
template <class T> int h_ct_ns(A a) { return 5500 + a.v; }
template <class T> int h_free(A a) { return 6000 + a.v; }
template <class T> int h_p0846(A a) { return 7000 + a.v; }
template <class T> int operator+(A a, A b) { return 8000 + a.v + b.v; }
template <class T> int operator+(A a) { return 9000 + a.v; }
} // namespace n

template <class T> int h_free(int x) { return 60 + x; }
struct W {
  int v;
  W(n::A a) : v(a.v) {}
};
template <class T> int operator+(W a, W b) { return 80 + a.v + b.v; }

struct Base {
  template <class T> static int h_base(int x) { return 30 + x; }
  template <class T> static int h_using(int x) { return 40 + x; }
};

struct B : Base {
  using Base::h_using;
  template <class T> static int h_static(int x) { return 10 + x; }
  template <class T> int h_nonstatic(int x) { return 20 + x; }
  template <class T> int run(T t) {
    return h_static<int>(t) + h_nonstatic<int>(t) + h_base<int>(t) + h_using<int>(t);
  }
};

template <class U> struct CT {
  template <class T> static int h_ct(int x) { return 50 + x; }
  template <class T> int h_ct_ns(int x) { return 50 + x; }
  template <class T> int run(T t) { return h_ct<int>(t) + h_ct_ns<int>(t); }
};

struct OpMem {
  template <class T> int operator+(int x) { return 90 + x; }
  template <class T> int run(T t) { return operator+<int>(t); }
};

struct OpStatic {
  template <class T> static int operator()(int x) { return 94 + x; }
  template <class T> int run(T t) { return operator()<int>(t); }
};

template <class T> int run_free(T t) {
  return h_free<int>(t) + (h_free<int>)(t) + h_p0846<int>(t);
}

template <class T> int run_op(T t) {
  return operator+<int>(t, t) + (operator+<int>)(t, t);
}

int main() {
  n::A a{1};
  std::printf(
      "%d %d %d %d %d %d\n",
      B{}.run(a),
      CT<int>{}.run(a),
      OpMem{}.run(a),
      OpStatic{}.run(a),
      run_free(a),
      run_op(a));
}
