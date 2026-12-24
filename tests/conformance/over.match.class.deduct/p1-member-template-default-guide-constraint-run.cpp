// [over.match.class.deduct]/1: the guide of a class template's implicit
// default constructor, with no parameters, keeps the constraints of a member
// class template, checked with the enclosing arguments at their own level.
// `typename M<O>::G{}` deduces `T` from its default argument `O`.
//@ std: c++20
//@ expect: run
struct Y { using x = int; char c[1]; };
struct Z { char c[2]; };
template <class T> concept Small = sizeof(T) == 1;
template <class O> struct M {
  template <class T = O> requires Small<T> struct G {};
  template <class T = O> requires(sizeof(O) == 1) struct H {};
  template <class T = int> requires(sizeof(T) == 4 && sizeof(O) == 2) struct K {};
};
template <class O> auto g(int) -> decltype(typename M<O>::G{}, 1) { return 1; }
template <class O> int g(long) { return 2; }
template <class O> auto h(int) -> decltype(typename M<O>::H{}, 1) { return 1; }
template <class O> int h(long) { return 2; }
template <class O> auto k(int) -> decltype(typename M<O>::K{}, 1) { return 1; }
template <class O> int k(long) { return 2; }
int main() {
  if (g<Y>(0) != 1 || g<Z>(0) != 2) return 1;
  if (h<Y>(0) != 1 || h<Z>(0) != 2) return 2;
  if (k<Y>(0) != 2 || k<Z>(0) != 1) return 3;
}
