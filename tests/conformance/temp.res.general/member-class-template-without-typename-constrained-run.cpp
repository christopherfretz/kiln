// [temp.res.general]/4: as member-class-template-without-typename-run.cpp,
// with a constraint on the member class template that holds. The guess that
// `M<O>::G` is a type must not make the first overload viable.
//@ std: c++20
//@ expect: run
struct Y { char c[1]; };
template <class O> struct M {
  template <class T> requires(sizeof(T) == 1) struct G { G(T) {} };
};
template <class O, class T> auto f(int) -> decltype(M<O>::G(T{}), 1) { return 1; }
template <class O, class T> int f(long) { return 2; }
int main() { return f<Y, Y>(0) == 2 ? 0 : 1; }
