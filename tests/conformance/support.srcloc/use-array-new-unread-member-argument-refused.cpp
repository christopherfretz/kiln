// [temp.deduct.general]/7, [temp.inst]/3, spec/ast.md §5.8 "Position"
// (WP-6073): as use-array-new-unread-member-refused.cpp, in a default
// template argument. GCC 16.1 takes the template
// (docs/status/deviations.md).
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang crashes here
//@ diag: 13:47 error "no matching constructor for initialization of 'None'"
constexpr int line(int l = __builtin_LINE()) { return l; }
struct None { int v; constexpr None(int a) : v(a) {} };
template <int I> struct Value {};
template <class E> struct Member {
  E *p = new E[line() < 1000 ? 2 : 4]{{1}, {2}};
  constexpr int get() { int r = p[0].v; delete[] p; return r; }
};
#line 1500
template <class T, class = Value<Member<T>{}.get()>> int argument(T *) { return 1; }
int argument(...);
int a = argument((None *)nullptr);
