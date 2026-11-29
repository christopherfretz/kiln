// Unqualified template-id calls (spec/sema-overload.md §2.2, spec/ast.md
// §18.12, WP-3785): the written-reference `found_at_definition` ADL and
// `+base` flags agree with the `UnresolvedLookupExpr` ADL bit across class
// member templates (direct, inherited, using-declared, member operator
// templates), free function/operator templates, parenthesized callees,
// block-scope declarations, and P0846 empty lookups.
//@ std: c++23
//@ written-refs: template-id-adl.refs
namespace n {
struct A {
  int v;
  operator int() const { return v; }
};
template <class T> int h(A a) { return 1000 + a.v; }
template <class T> int ff(A a) { return 2000 + a.v; }
template <class T> int p0846(A a) { return 3000 + a.v; }
template <class T> int operator+(A a, A b) { return 4000 + a.v + b.v; }
} // namespace n

struct W {
  int v;
  W(n::A a) : v(a.v) {}
};
template <class T> int ff(int x) { return 1 + x; }
template <class T> int operator+(W a, W b) { return 2 + a.v + b.v; }

struct Base {
  template <class T> static int hb(int x) { return 3 + x; }
  template <class T> static int operator()(int x) { return 4 + x; }
};
template <class U> struct DepBase {};

struct B : Base {
  template <class T = int> static int h(int x) { return 5 + x; }
  template <class T> int run(T t) { return h<int>(t) + h(t) + hb<int>(t) + operator()<int>(t); }
};

template <class U> struct D : Base, DepBase<U> {
  template <class T> int run(T t) { return hb<int>(t) + operator()<int>(t); }
};

template <class T> int run_free(T t) {
  return ff<int>(t) + (ff<int>)(t) + p0846<int>(t) + operator+<int>(t, t) + (operator+<int>)(t, t);
}

int use() {
  n::A a{1};
  return B{}.run(a) + D<int>{}.run(a) + run_free(a);
}
