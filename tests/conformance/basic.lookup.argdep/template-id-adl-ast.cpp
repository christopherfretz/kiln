//@ expect: ast
//@ std: c++23
//@ oracle: clang
//@ requires: clang>=19
// [basic.lookup.argdep]/1-3, [temp.names]/3 (spec/sema-overload.md §2.2,
// WP-3785): an unqualified call with explicit template arguments computes
// its ADL bit identically to a plain name — no ADL when ordinary lookup
// finds a class member (direct, inherited, via using-declaration, or member
// operator template), a member variable / variable template, or a
// block-scope function declaration; ADL when ordinary lookup finds only
// non-member functions/templates (including operator templates and
// block-scope using-declarations) or nothing (P0846).
namespace n {
struct A {};
template <class T> void h(n::A);
template <class T> void hb(n::A);
template <class T> void hu(n::A);
template <class T> void ff(n::A);
template <class T> void bu(n::A);
template <class T> void p0846(n::A);
template <class T> void operator+(n::A, n::A);
template <class T> void operator-(n::A, n::A);
} // namespace n

struct Tag {};
struct Functor {
  void operator()(n::A) const;
};
template <class T> void ff(int);
namespace m {
template <class T> void bu(int);
}
template <class T> void operator+(Tag, Tag);

struct Base {
  template <class T> static void hb(n::A);
  template <class T> static void hu(n::A);
};

struct B : Base {
  using Base::hu;
  template <class T> static void h(n::A);
  Functor mv;
  static Functor smv;
  template <class T> static Functor mvt;
  template <class T> void run(T t) {
    h<int>(t);
    h<T>(t);
    h(t);
    hb<int>(t);
    hb(t);
    hu<int>(t);
    hu(t);
    mv(t);
    smv(t);
    mvt<T>(t);
  }
};

template <class U> struct CT {
  template <class T> static void h(n::A);
  template <class T> void run(T t) {
    h<int>(t);
    h(t);
  }
};

struct OpB {
  template <class T> static void operator()(n::A);
  template <class T> void run(T t) {
    operator()<int>(t);
    operator()<T>(t);
    operator()(t);
  }
};

template <class T> void test_free(T t) {
  ff<int>(t);
  ff(t);
  (ff<int>)(t);
  ::ff<int>(t);
  p0846<int>(t);
  p0846(t);
}

template <class T> void test_block(T t) {
  void bf(int);
  void bf(double);
  bf(t);
}

using m::bu;
template <class T> void test_using(T t) {
  bu<int>(t);
  bu(t);
}

template <class T> void test_op(T t) {
  operator+<int>(t, t);
  operator+<T>(t, t);
  (operator+<int>)(t, t);
  ::operator+<int>(t, t);
  operator+(t, t);
  operator-<int>(t, t);
}
