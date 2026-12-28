//@ expect: compile-ok
//@ std: c++20
//@ args: -Wno-potentially-evaluated-expression -Wno-unused-value
//@ strict-diags
// Deciding a nested requirement needs what its evaluated `typeid`
// names ([expr.prim.req.nested]/2, [expr.typeid]/4), also when nothing in the
// requirement depends on a template parameter (WP-5599).
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { constexpr virtual ~P() {} };
struct D : P {};
inline constexpr D d;
template<class T, int N> constexpr const P &vr = d;
template<class T, int N> constexpr const P &outer = vr<T, N>;
template<class T, int N> constexpr const P &fn() { return d; }
template<class T, int N> struct S { static constexpr const P &r = d; };
#define IS_D(...) &typeid(__VA_ARGS__) == &typeid(D)
static_assert(requires { requires IS_D(vr<int, 1>); });
static_assert(requires { requires IS_D(outer<int, 2>); });
static_assert(requires { requires IS_D(fn<int, 3>()); });
static_assert(requires { requires IS_D(S<int, 4>::r); });
static_assert(requires { requires IS_D((0, vr<int, 5>)); });
static_assert(requires { requires IS_D(true ? vr<int, 6> : S<int, 6>::r); });
static_assert(requires { requires requires { requires IS_D(vr<int, 7>); }; });
constexpr bool value = requires { requires IS_D(vr<int, 8>); };
static_assert(value);
using Bound = int[requires { requires IS_D(vr<int, 9>); } ? 1 : -1];
template<class T> concept C = requires { requires IS_D(vr<int, 10>); T(); };
static_assert(C<int>);
template<class T> concept Dependent = requires { requires IS_D(vr<T, 11>); };
static_assert(Dependent<int>);
template<class T> void f() { static_assert(requires { requires IS_D(vr<int, 12>); }); }
// An unevaluated operand needs no definition.
template<class T> const P &no_definition = T::nope;
static_assert(requires { requires sizeof(typeid(no_definition<int>)) != 0; });
static_assert(requires { requires IS_D(vr<int, sizeof(no_definition<int>)>); });
