// [temp.arg.template]. Requesting written references should not overflow the stack.
//@ expect: compile-ok
//@ std: c++20
//@ args: -fkiln-dump-written-refs -fkiln-written-ref-keys
//@ skip(clang): kiln-specific flags and Clang rejects the program
//@ skip(gcc): kiln-specific flags
struct X {}; struct Y { char c[2]; }; template <bool V> struct B {};
template <class T> struct M {
  template <template <class U, B<requires { requires [] { return sizeof(T) == 1; }() && sizeof(U) == 99; }> *> class TT> int f(TT<int, nullptr> *) { return 1; }
  template <class U, B<true> *> struct G1 {}; };
template <class A> auto t(int) -> decltype(M<A>().template f<M<A>::template G1>(nullptr)) { return 1; }
template <class A> int t(...) { return 2; }
int a = t<X>(0), b = t<Y>(0);
