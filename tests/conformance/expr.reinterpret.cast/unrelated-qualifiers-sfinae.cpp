// [expr.reinterpret.cast]/2, [expr.const.cast]/8 (CWG 330): clang's
// extension is a substitution failure even when disabled or remapped.
//@ expect: compile-ok
//@ std: c++17
//@ args: -Wno-cast-qual-unrelated
//@ strict-diags
template<class T> T& lvalue();
struct X {};
typedef const volatile int A[1][2][3];
typedef int *const X::* *B2;
using M2 = B2 X::*;

template<class T> constexpr int pointer(decltype(reinterpret_cast<B2*>(lvalue<T*>()), 1)) { return 1; }
template<class T> constexpr int pointer(...) { return 2; }
static_assert(pointer<A>(0) == 2);

#pragma clang diagnostic push
#pragma clang diagnostic warning "-Wcast-qual-unrelated"
template<class T> constexpr int reference(decltype(reinterpret_cast<B2*&>(lvalue<T*>()), 1)) { return 1; }
#pragma clang diagnostic error "-Wcast-qual-unrelated"
template<class T> constexpr int member(decltype(reinterpret_cast<M2>(lvalue<T X::*>()), 1)) { return 1; }
#pragma clang diagnostic pop
template<class T> constexpr int reference(...) { return 2; }
template<class T> constexpr int member(...) { return 2; }
static_assert(reference<A>(0) == 2);
static_assert(member<A>(0) == 2);
