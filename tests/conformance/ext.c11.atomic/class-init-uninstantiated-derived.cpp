// Clang extension (class-init.cpp): an _Atomic(T) object of class type T is
// initialized from a class derived from T. Whether the source class is
// derived depends on its completeness, so a class template specialization
// not instantiated yet is instantiated then, and the answer does not depend
// on an earlier instantiation: `D<long>` here, `D<int>` beforehand
// (WP-5056). Matches clang 19 and 22.
//@ expect: compile-ok
//@ std: c++17
//@ strict-diags
struct Meta { int d; };
template <class T> struct D : Meta {};

extern D<long> x;
void f() { _Atomic(Meta) a = x; _Atomic(Meta) b(x); (void)a; (void)b; }

using force = decltype(sizeof(D<int>));
extern D<int> y;
void g() { _Atomic(Meta) a = y; _Atomic(Meta) b(y); (void)a; (void)b; }
