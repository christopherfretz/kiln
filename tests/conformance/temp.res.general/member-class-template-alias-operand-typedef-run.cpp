// [temp.res.general]/4: as member-class-template-alias-operand-run.cpp, with
// a typedef for the alias template specialization.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 takes `A` for `Y`; clang 22 and GCC have the answers here
struct Y { static constexpr int n = 1; };
struct Z { char c[2]; };
template <class> using Always = Y;
template <class O> struct M {
  template <class T> requires(sizeof(O) != 2) struct X { X(T) {} };
};
template <class Q> struct E {
  using A = Always<Q>;
  using B = Y;
  static constexpr bool alias = requires { M<decltype(A::n)>::X(Z{}); };
  static constexpr bool known = requires { M<decltype(B::n)>::X(Z{}); };
};
int main() { return !E<Y>::alias && E<Y>::known ? 0 : 1; }
