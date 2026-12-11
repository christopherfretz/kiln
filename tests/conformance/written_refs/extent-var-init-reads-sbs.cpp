// `__builtin_structured_binding_size` in a variable's initialization
// (WP-5058, spec/ast.md §18.14.11) notes its operand, as every trait but a
// structural or qualifier one does: `LB`'s base is picked by a `noexcept`
// in `HB`'s base clause (its `BaseClause` key charges), so a key reading
// the variable, a variable template or a namespace-scope variable,
// charges; the same shapes over `LBC`, whose base is picked by `__is_same`,
// stay complete.
//@ std: c++20
//@ requires: clang>=22
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-reads-sbs.refs

template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC { static constexpr T value = V; };
struct Meta {};
struct OB { int a, b; };
template <class T> struct HB : Pick<noexcept(W<T>()), Meta, OB>::type {};
template <class T> struct HBC : Pick<__is_same(T, long), Meta, OB>::type {};
struct LB : HB<long> {};
struct LBC : HBC<long> {};

// Charged (`unaccounted=1`).
template <class T> constexpr T v1 = __builtin_structured_binding_size(LB) == 0 ? 1 : 2;
template <class T> using S1 = IC<T, v1<T>>;
using s1 = S1<int>;
constexpr int n2 = __builtin_structured_binding_size(LB) == 0 ? 1 : 2;
template <class T> using S2 = IC<int, n2 + 0 * sizeof(T)>;
using s2 = S2<int>;

// Complete (`unaccounted=0`).
template <class T> constexpr T cv1 = __builtin_structured_binding_size(LBC) == 0 ? 1 : 2;
template <class T> using CS1 = IC<T, cv1<T>>;
using cs1 = CS1<int>;
constexpr int cn2 = __builtin_structured_binding_size(LBC) == 0 ? 1 : 2;
template <class T> using CS2 = IC<int, cn2 + 0 * sizeof(T)>;
using cs2 = CS2<int>;
