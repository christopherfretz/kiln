// WP-4599. The definition takes the friend declaration's target scope.
//@ std: c++20
//@ expect: compile-ok
//@ skip(clang): Clang puts the definition in the outer namespace and leaves the name hidden in the inline namespace

namespace N { inline namespace I {
struct Holder { friend struct S; template<class> friend struct T; };
} }
struct N::S {};
template<class U> struct N::T { static constexpr int size = sizeof(U); };
static_assert(__is_same(N::S, N::I::S));
static_assert(N::I::T<int>::size == sizeof(int));
