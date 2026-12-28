// The operand of an ill-formed `^^` in the written-reference table
// (WP-5560, spec/ast.md §18.4.1): the entity when lookup finds exactly
// one (a private member, a non-type template parameter, a function that a
// using-declaration names, a concept-id), else `(unresolved)`, as for a
// name that is not found. `^^Dep::a` with a dependent base is WP-5654.
// `^^T::M` without `typename` names the type its specialization finds.
//@ expect: compile-fail
//@ written-refs: reflect-operand-invalid.refs
//@ std: c++26
//@ args: -freflection
//@ skip(clang): clang does not implement P2996 reflection
using info = decltype(^^int);
int ov(int); int ov(long);
template <class T> int two(T); template <class T> int two(T *);
struct S { S(); int a; struct M { }; }; class P { int a; };
template <class T> struct CT { int a; };
template <class T> concept C = true;
namespace q { int f(); struct T; int ov(int); int ov(long); }

constexpr info r1 = ^^ov;
constexpr info r2 = ^^q::ov;
constexpr info r3 = ^^two<int>;
constexpr info r4 = ^^nope;
constexpr info r5 = ^^q::nope;
constexpr info r6 = ^^S::nope;
constexpr info r7 = ^^S::S;
constexpr info r8 = ^^P::a;
template <int N> constexpr info r9 = ^^N;
constexpr info s1 = ^^C<S>;
constexpr info s2 = ^^S::template a;
using q::f;
constexpr info s3 = ^^f;
template <class T> struct Dep : CT<T> { static constexpr info r = ^^Dep::a; };
template <class T> constexpr info s4 = ^^T::M;
constexpr info s5 = s4<S>;
