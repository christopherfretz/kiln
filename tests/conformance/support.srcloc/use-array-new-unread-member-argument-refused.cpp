// [temp.deduct.general]/7, [temp.inst]/3, spec/ast.md §5.8 "Position"
// (WP-6073): as use-array-new-unread-member-refused.cpp, in a default
// template argument, also where the constant reads such an element. GCC 16.1
// takes the template in the first case and the other function in the second
// (docs/status/deviations.md).
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang crashes here
//@ diag: 16:47 error "no matching constructor for initialization of 'None'"
//@ diag: 16:47 error "no matching constructor for initialization of 'Read'"
constexpr int line(int l = __builtin_LINE()) { return l; }
struct None { int v; constexpr None(int a) : v(a) {} };
struct Read { int v; constexpr Read(int a) : v(a) {} };
template <int I> struct Value {};
template <class E> struct Member {
  E *p = new E[line() < 1000 ? 2 : 4]{{1}, {2}};
  constexpr int get(int i) { int r = p[i].v; delete[] p; return r; }
};
#line 1500
template <class T, class = Value<Member<T>{}.get(0)>> int argument(T *) { return 1; }
int argument(...);
int a = argument((None *)nullptr);
template <class T, class = Value<Member<T>{}.get(3)>> int read(T *) { return 1; }
int read(...);
int b = read((Read *)nullptr);
