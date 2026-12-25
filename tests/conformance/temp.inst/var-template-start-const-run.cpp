//@ expect: run
//@ std: c++17
//@ skip(gcc): GCC starts the variable only when the template is instantiated
// WP-5674: a `const` static data member can be usable in constant expressions,
// so naming it in a template needs its definition at once (as in clang): it
// starts although the template is never instantiated.
inline int started[3];
inline int start(int n) { ++started[n]; return n; }
template<int N> struct C { static const int m; };
template<int N> const int C<N>::m = start(N);
template<class U> int never() { return C<1>::m; }
template<class U> int once() { return C<2>::m; }
int called = once<int>();
int main() { return started[1] != 1 ? 1 : started[2] != 1 ? 2 : 0; }
