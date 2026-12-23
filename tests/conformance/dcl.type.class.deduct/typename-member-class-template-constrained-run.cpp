// [dcl.type.class.deduct]/2, [over.match.class.deduct]/1: the member class
// template named by `typename M<O>::G` is constrained on the enclosing
// argument, which its implicit guide checks at its own level: the cast is
// valid for (Y, Z) and not for (Z, Y).
//@ std: c++20
//@ expect: run
struct Y { using x = int; char c[1]; };
struct Z { using x = int; char c[2]; };
template <class O> struct M {
  template <class T> requires(sizeof(O) == 1) struct G { G(T, O) {} };
  // One requires-expression over all three levels, `U` before the last.
  template <class T> struct H {
    template <class U> H(T, U)
      requires requires(U u) { requires sizeof(U) == 2; typename T::x; requires sizeof(O) == 1; } {}
  };
};
template <class O, class T> auto pick(int) -> decltype(typename M<O>::G(T{}, O{}), 1) { return 1; }
template <class O, class T> int pick(long) { return 2; }
template <class O, class U> auto three(int) -> decltype(typename M<O>::H(Y{}, U{}), 1) { return 1; }
template <class O, class U> int three(long) { return 2; }
int main() {
  if (pick<Y, Z>(0) * 10 + pick<Z, Y>(0) != 12) return 1;
  if (three<Y, Z>(0) * 10 + three<Z, Y>(0) != 12) return 2;
  if (three<Y, Y>(0) * 10 + three<Z, Z>(0) != 22) return 3;
}
