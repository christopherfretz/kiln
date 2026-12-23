// [temp.constr.normal]/1.4: a concept-id stands for the normal form of its
// concept, whose atomic constraints need not name an argument that the
// enclosing one makes invalid. Through an alias template, as without it.
// Each digit is 1 where the guide is viable.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang substitutes the enclosing argument when it forms the alias template's guide, "no type named 'x' in 'Z'"
struct Y { static constexpr bool v = true; using x = int; };
struct Z { static constexpr bool v = false; };
template <class X> concept V = X::v;
template <class X> concept Any = true;
template <class X> concept Uses = sizeof(X) == sizeof(int);
template <class X> concept Same = Any<X>;
template <class A, class B> concept AnyAnd = Same<A> && V<B>;
template <class A, class B> concept UsesOr = Uses<A> || V<B>;

template <class O> struct Argument {
  template <class T> requires(Any<typename O::x> || V<T>) struct G { G(T, O) {} };
  template <class T> using A = G<T>;
};
template <class O> struct ArgumentAnd {
  template <class T> requires((Any<typename O::x>) && (V<T>)) struct G { G(T, O) {} };
  template <class T> using A = G<T>;
};
template <class O> struct ArgumentInner {
  template <class T> requires AnyAnd<typename O::x, T> struct G { G(T, O) {} };
  template <class T> using A = G<T>;
};
template <class O> struct ArgumentUsed {
  template <class T> requires UsesOr<typename O::x, T> struct G { G(T, O) {} };
  template <class T> using A = G<T>;
};
template <class O> struct ArgumentNot {
  template <class T> requires(!Any<typename O::x> || V<T>) struct G { G(T, O) {} };
  template <class T> using A = G<T>;
};
#define FORM(M)                                                               \
  template <class T, class O>                                                 \
  constexpr auto p##M(int) -> decltype(typename M<O>::A{T{}, O{}}, 1) {       \
    return 1;                                                                 \
  }                                                                           \
  template <class T, class O> constexpr int p##M(long) { return 0; }          \
  constexpr int v##M() {                                                      \
    return pM(p##M, Y, Y) * 1000 + pM(p##M, Y, Z) * 100 +                     \
           pM(p##M, Z, Y) * 10 + pM(p##M, Z, Z);                              \
  }
#define pM(f, T, O) f<T, O>(0)
FORM(Argument)
FORM(ArgumentAnd)
FORM(ArgumentInner)
FORM(ArgumentUsed)
FORM(ArgumentNot)

// `Any<typename O::x>` is `true`, naming nothing.
static_assert(vArgument() == 1111 && vArgumentAnd() == 1100);
// Another concept in between.
static_assert(vArgumentInner() == 1100);
// `sizeof(X)` names the invalid argument: that atom is not satisfied.
static_assert(vArgumentUsed() == 1110);
// `!Any<typename O::x>` is one atomic constraint, not satisfied for `Z`.
static_assert(vArgumentNot() == 1100);
int main() {
  if (vArgument() != 1111) return 1;
  if (vArgumentAnd() != 1100) return 2;
  if (vArgumentInner() != 1100) return 3;
  if (vArgumentUsed() != 1110) return 4;
  if (vArgumentNot() != 1100) return 5;
}
