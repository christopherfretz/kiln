// [over.match.class.deduct]/3, [expr.prim.req.general]/5: a
// requires-expression that names the enclosing class's `O` after a
// requirement on a later parameter, in each place an alias template's guide
// is formed from: the constraint that a default argument decides, the type
// of a constant template parameter of the alias, of a namespace-scope alias
// and of a member one. `all` packs the answers for (O, T) = (Y, Y), (Y, Z),
// (Z, Y), (Z, Z): 1 where the guide is viable, 2 where it is not.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 calls the nested requirement a non-constant expression, clang 22 keeps the array bound of the member alias's guide, "no known conversion from 'char (*)[3]' to 'char (*)[N]'"; GCC 16.1 runs it
struct Y { using x = int; char c[1]; };
struct Z { char c[2]; };
template <bool B> struct Select { using type = int; };
template <> struct Select<false> { using type = void *; };
template <bool B> using Sel = typename Select<B>::type;
#define SMALL_T_THEN_O requires(T u) { u.c; requires sizeof(u) == 1; typename O::x; }

// The default argument of a constant parameter that is the constraint.
template <class O> struct Default {
  template <class T, bool B = SMALL_T_THEN_O> requires B struct G { G(T) {} };
  template <class Q> using A = G<Q>;
};
template <class O, class T> auto dflt(int) -> decltype(typename Default<O>::A(T{}), 1) { return 1; }
template <class O, class T> int dflt(long) { return 2; }

// The alias's own constant parameter: its type is the pointer type, which 1
// does not convert to, where a requirement fails.
template <class T, class O, int N> struct Const { Const(T, O, char (*)[N]) {} };
template <class O, class T, class U = int, Sel<SMALL_T_THEN_O> N = 1>
using ConstAlias = Const<T, O, N>;
template <class O, class T>
auto constant(int) -> decltype(ConstAlias(T{}, O{}, (char(*)[3])0), 1) { return 1; }
template <class O, class T> int constant(long) { return 2; }

// The same in a member alias template.
template <class O> struct Member {
  template <class T, int N> struct G { G(T, char (*)[N]) {} };
  template <class T, class U = int, Sel<SMALL_T_THEN_O> N = 1> using A = G<T, N>;
};
template <class O, class T>
auto member(int) -> decltype(typename Member<O>::A(T{}, (char(*)[3])0), 1) { return 1; }
template <class O, class T> int member(long) { return 2; }

#define ALL(f) (f<Y, Y>(0) * 1000 + f<Y, Z>(0) * 100 + f<Z, Y>(0) * 10 + f<Z, Z>(0))
int main() {
  if (ALL(dflt) != 1222) return 1;
  if (ALL(constant) != 1222) return 2;
  if (ALL(member) != 1222) return 3;
}
