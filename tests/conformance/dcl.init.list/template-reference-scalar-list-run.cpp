// [dcl.init.list]/3.9, /3.10: in a template `const int &r = {i};` binds to i,
// `const int &r = {{i}};` to a temporary made from i, which a later change of
// i does not reach. The instantiation keeps the difference (WP-6441).
//@ expect: run
//@ std: c++14
//@ args: -Wno-many-braces-around-scalar-init
//@ stdout: 1 1 1 1 1 1 1 1 1 1
//@ stdout: 9 9 9 0
extern "C" int printf(const char *, ...);
struct A { int a; };
struct BitField { int b : 5; };
template <class P> int copy() { int i = 1; const int &r = {{i}}; i = 9; return r; }
template <class P> int direct() { int i = 1; const int &r{{i}}; i = 9; return r; }
template <class P> int three() { int i = 1; const int &r = {{{i}}}; i = 9; return r; }
template <class P> int stat() { static int i = 1; static const int &r = {{i}}; i = 9; return r; }
template <class P> int xvalue() { int i = 1; const int &r = {{static_cast<int &&>(i)}}; i = 9; return r; }
template <class P> int converted() { int i = 1; const long &r = {i}; i = 9; return static_cast<int>(r); }
template <class P> int pointer() { int i = 1, *p = &i; int *const &r = {{p}}; p = nullptr; return r != nullptr; }
template <class P> int enumeration() { enum E { a, b } e = b; const E &r = {{e}}; e = a; return r; }
template <class P> int member() { A a{1}; const int &r = {{a.a}}; a.a = 9; return r; }
template <class P> int bit_field() { BitField x{1}; const int &r = {x.b}; x.b = 9; return r; }

template <class P> int same() { int i = 1; const int &r = {i}; i = 9; return r; }
template <class P> int same_xvalue() { int i = 1; const int &r = {static_cast<int &&>(i)}; i = 9; return r; }
template <class P> int same_member() { A a{1}; const int &r{a.a}; a.a = 9; return r; }
template <class P> int same_pointer() { int i = 1, *p = &i; int *const &r = {p}; p = nullptr; return r != nullptr; }

int main() {
  printf("%d %d %d %d %d %d %d %d %d %d\n", copy<int>(), direct<int>(), three<int>(), stat<int>(), xvalue<int>(), converted<int>(),
         pointer<int>(), enumeration<int>(), member<int>(), bit_field<int>());
  printf("%d %d %d %d\n", same<int>(), same_xvalue<int>(), same_member<int>(), same_pointer<int>());
}
