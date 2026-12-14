// [temp.dep.constexpr]/5 (WP-5147): an `annotate` attribute argument naming
// the address of a templated static (a static data member of the current
// instantiation, spelled `&s`, `&C::s` or `&C<T>::s`, or a function
// template's local static) is value-dependent, so each specialization's
// annotation on a local names that specialization's own object, as clang
// 19 and 22 emit it in `llvm.var.annotation`.
template <class T> struct C {
  static int s;
  int g() { [[clang::annotate("y", &s)]] int v = 0; return v; }
  int h() { [[clang::annotate("y", &C::s)]] int v = 0; return v; }
  int k() { [[clang::annotate("y", &C<T>::s)]] int v = 0; return v; }
};
template <class T> int C<T>::s = sizeof(T);
template <class T> int f() { static int s; [[clang::annotate("y", &s)]] int v = 0; return v; }
int main() {
  return C<int>().g() + C<int>().h() + C<int>().k() + C<long>().g() + f<int>() +
         f<long>();
}
