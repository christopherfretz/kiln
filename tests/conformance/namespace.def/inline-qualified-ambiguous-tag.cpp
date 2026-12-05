// WP-4543: Clang discards a qualified tag definition when its
// redeclaration lookup finds distinct tags in the inline namespace set.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ skip(gcc): GCC 16.1 rejects the ambiguous qualified tag definition

template<class T> concept Complete = requires { sizeof(T); };

namespace N {
  struct S { int a; };
  using Original = S;
  inline namespace I { struct S; }
  struct N::S { int b; };
  static_assert(!Complete<I::S>);
  static_assert(requires(Original v) { v.a; });
}

namespace M {
  struct S;
  using Original = S;
  inline namespace I { struct S; }
}
// Neither earlier tag is defined and the discarded body is not checked.
struct M::S { UnknownType body; };
static_assert(!Complete<M::Original>);
static_assert(!Complete<M::I::S>);

namespace A { inline namespace I { struct S; } }
struct A::S { int value; };
static_assert(requires(A::I::S v) { v.value; });
