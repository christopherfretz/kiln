// [temp.res.general]/4: `M<decltype(sizeof(Q))>::G(x)` without `typename`,
// where the primary's `G` has no constraint and the one of a partial
// specialization has. The class is deduced with the pattern's argument
// (WP-6539), so the instantiation refuses that `G`, also when the
// specialization is declared after the use.
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): another message, at the parenthesis
//@ diag: 14:3 error "no viable constructor or deduction guide for deduction of template arguments of 'M<decltype(sizeof(char *))>::G'"
//@ diag: 18:32 note "in instantiation of function template specialization 'f<char *>' requested here"
struct Z { char c[2]; };
template <class O> struct M { template <class T> struct G { G(T) {} }; };
template <class Q> int f() {
  M<decltype(sizeof(Q))>::G(Z{});
  return 0;
}
template <class O> struct M<O *> { template <class T> requires(sizeof(O) == 1) struct G { G(T) {} }; };
int main() { return f<int>() + f<char *>(); }
