// [expr.mptr.oper]/6, [expr.reinterpret.cast]/2: neither extension
// participates in overload selection even when its warning is disabled.
//@ args: -std=c++17 -Wno-c++20-extensions -Wno-cast-qual-unrelated
template<class T> T value();
template<class T> T& lvalue();
struct S { int f() const &; };
struct X {};
typedef const volatile int A[1][2][3];
typedef int *const X::* *B2;

template<class T> constexpr int member(decltype((value<T>().*(&T::f))(), 1)) { return 1; }
template<class T> constexpr int member(...) { return 2; }
template<class T> constexpr int cast(decltype(reinterpret_cast<B2*>(lvalue<T*>()), 1)) { return 1; }
template<class T> constexpr int cast(...) { return 2; }

int member_result() { return member<S>(0); }
int cast_result() { return cast<A>(0); }
