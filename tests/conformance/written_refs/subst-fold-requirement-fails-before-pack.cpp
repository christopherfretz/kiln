// Substitution keys (spec/ast.md §18.14.3) of a fold whose pack stands behind a
// requirement that fails ([expr.prim.req.general]/5, [temp.variadic]/8): the
// key keeps the unresolved row of the failed name, the skipped one is counted
// as in the control without a pack (`C`), and the other argument, for which the
// requirement holds, records each element's.
//@ written-refs: subst-fold-requirement-fails-before-pack.refs
//@ args: -fkiln-written-ref-keys --target=aarch64-unknown-linux-gnu
//@ std: c++20
template <class T> concept Big = requires { typename T::big; };
struct No1 {}; struct Yes1 { using big = int; };
struct E1 { static constexpr int k = 1; using type = int; }; struct E2 { static constexpr int k = 2; };
template <class...> struct L {};
template <class T, class Q> struct P { static constexpr int v = 0; };
// The first requirement fails for No1: E1::type is never looked up.
template <class T, class... Ts>
  requires (!requires { typename T::big; typename Ts::type; } && ...)
struct P<T, L<Ts...>> { static constexpr int v = 1; };
template <class T, class Q> struct R { static constexpr int v = 0; };
template <class T, class... Ts>
  requires (requires { requires Big<T>; Ts::k; } && ...)
struct R<T, L<Ts...>> { static constexpr int v = 1; };
template <class T, class... Ts> constexpr int f() { return (0 + ... + (requires { typename T::big; typename Ts::type; } ? 1 : 10)); }
static_assert(P<No1, L<E1, E2>>::v == 1);
static_assert(P<Yes1, L<E1, E2>>::v == 0);
static_assert(P<Yes1, L<E2, E2>>::v == 1);
static_assert(R<No1, L<E1, E2>>::v == 0);
static_assert(R<Yes1, L<E1, E2>>::v == 1);
static_assert(f<No1, E1, E2>() == 20);
static_assert(f<Yes1, E1, E2>() == 11);
template <class T, class U> struct C { static constexpr int v = 0; };
template <class T, class U>
  requires (!requires { typename T::big; typename U::type; })
struct C<T, U*> { static constexpr int v = 1; };
static_assert(C<No1, E1*>::v == 1);
static_assert(C<Yes1, E1*>::v == 0);
