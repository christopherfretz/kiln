// [dcl.type.class.deduct]/2, [temp.res.general]/4: the smallest forms, a
// functional cast and overload resolution on it.
//@ std: c++20
//@ expect: run
struct Y {};
template <class O> struct M { template <class T> struct G { G(T, O) {} }; };
template <class O, class T> int cast() { auto x = typename M<O>::G(T{}, O{}); return 5; }
template <class O, class T> auto pick(int) -> decltype(typename M<O>::G(T{}, O{}), 1) { return 1; }
template <class O, class T> int pick(long) { return 2; }
int main() { return cast<Y, Y>() == 5 && pick<Y, Y>(0) == 1 ? 0 : 1; }
