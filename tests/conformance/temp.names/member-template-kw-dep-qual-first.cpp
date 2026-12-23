// [temp.names]/5 (CWG1835): `p->template X<int>::...` when `X` is only a
// member template of the dependent object's class (not visible in the
// enclosing lexical scope). Split into follow-up WP-5531.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-5531 unqualified dependent template-id first qualifier after `.`/`->`

namespace detail {
template<class> struct X {
  static int k() { return 1; }
  template<class> static int tk() { return 2; }
  template<class> struct Y { static int k() { return 3; } };
  ~X() {}
};
}
struct Sub : detail::X<int>, detail::X<int>::Y<char> {};

template<class T> int g1(T* p) { return p->template X<int>::template tk<int>(); }
template<class T> int g2(T* p) { return p->template X<int>::k(); }
template<class T> int g3(T* p) { return p->template X<int>::template Y<char>::k(); }
template<class T> void g4(T* p) { p->template X<int>::~X(); }

int use(Sub* s, detail::X<int>* x) {
  g4(x);
  return g1(s) + g2(s) + g3(s);
}
