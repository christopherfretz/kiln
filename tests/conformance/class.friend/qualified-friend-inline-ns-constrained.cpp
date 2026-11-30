// [dcl.meaning]/1, [temp.over.link]: a qualified friend function template inside
// a class template targeting a namespace with an inline namespace matches by
// template head and constraints, not only pattern function type.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 15:76 error "'secret' is a private member of"

namespace N {
inline namespace I {
template <class T> requires (sizeof(T) > 1) void f(int);
}
template <class T> void f(int);
template <class V> class S { static const int secret = 7; template <class T> friend void N::f(int); };
// Not a friend: its head requires-clause differs from the friend declaration.
template <class T> requires (sizeof(T) > 1) void I::f(int) { (void)S<int>::secret; }
// Friend: head and constraints match.
template <class T> void f(int) { (void)S<int>::secret; }
} // namespace N

void use() {
  N::I::f<long>(0);
  N::f<long>(0);
}
