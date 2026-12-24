// [over.match.class.deduct]/3, [temp.constr.normal]/1.4: an alias template's
// guide keeps a constraint that is a concept-id whose argument the enclosing
// class makes invalid. The other operand of its disjunction still decides,
// with each argument at its own level. The answers are for (O, T) = (Y, Y),
// (Y, Z), (Z, Y), (Z, Z): 1 where the guide is viable, 2 where it is not.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang substitutes the enclosing argument when it forms the alias template's guide, "no type named 'x' in 'Z'"
struct Y { using x = int; char c[1]; };
struct Z { char c[2]; };
template <class T> concept Small = sizeof(T) == 1;

// The invalid argument is not in the requires-expression that decides, whose
// first requirement on a parameter is not its last one.
template <class T, class O, class I>
concept K1 = requires(T u) { u.c; requires sizeof(u) == 1; typename O::x; };
template <class O> struct Ctor {
  template <class T> struct G {
    G(T, O) requires K1<T, O, typename O::nope> || false {}
  };
  template <class Q> using A = G<Q>;
};
template <class O, class T> auto ctor(int) -> decltype(typename Ctor<O>::A(T{}, O{}), 1) { return 1; }
template <class O, class T> int ctor(long) { return 2; }

// The invalid argument is in the atom beside the one that decides.
template <class I, class T, class X> concept K2 = X::v || Small<T>;
template <class O> struct Head {
  template <class T> requires K2<typename O::x, T, int> struct G { G(T) {} };
  template <class T> using A = G<T>;
};
template <class O, class T> auto head(int) -> decltype(typename Head<O>::A(T{}), 1) { return 1; }
template <class O, class T> int head(long) { return 2; }

#define ALL(f) (f<Y, Y>(0) * 1000 + f<Y, Z>(0) * 100 + f<Z, Y>(0) * 10 + f<Z, Z>(0))
int main() {
  if (ALL(ctor) != 1222) return 1;
  if (ALL(head) != 1212) return 2;
}
