// [expr.mptr.oper]/6, P0704R1: before C++20, clang accepts the direct
// use as an extension but rejects it in substitution even if suppressed.
//@ expect: compile-ok
//@ std: c++17
//@ args: -Wno-c++20-extensions
//@ strict-diags
struct S { int f() const &; };
template<class T> T value();

template<class T> constexpr int detect(decltype((value<T>().*(&T::f))(), 1)) { return 1; }
template<class T> constexpr int detect(...) { return 2; }
static_assert(detect<S>(0) == 2);

#pragma clang diagnostic push
#pragma clang diagnostic error "-Wc++20-extensions"
template<class T> constexpr int promoted(decltype((value<T>().*(&T::f))(), 1)) { return 1; }
#pragma clang diagnostic pop
template<class T> constexpr int promoted(...) { return 2; }
static_assert(promoted<S>(0) == 2);

#pragma clang diagnostic push
#pragma clang diagnostic warning "-Wc++20-extensions"
template<class T> constexpr int warned(decltype((value<T>().*(&T::f))(), 1)) { return 1; }
#pragma clang diagnostic pop
template<class T> constexpr int warned(...) { return 2; }
static_assert(warned<S>(0) == 2);
