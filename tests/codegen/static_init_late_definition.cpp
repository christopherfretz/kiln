// Static storage `const` variables whose initializer calls a `constexpr`
// function defined only after them (WP-5584): not constant-initialized,
// decided at the declaration. A variable clang emits where it is declared
// is initialized dynamically (`ns`, `ext`, `X<int>::m`, `vt<int>`, the
// static local of `g`); one it defers to the end of the unit is folded
// there outside a constant context (`t<int>`'s static local, 55). The
// instantiations of `t`, `X` and `vt` share one initializer: the `<int>`
// ones come before `f` is defined, the `<long>` ones after, where the
// initializer is constant (30). Run results and the recorded words:
// crates/kiln_driver/tests/late_definition_init.rs.
constexpr int f(int);
static const int ns = f(1);
extern const int ext;
const int ext = f(2);
int g() {
  static const int v = f(3);
  const int *p = &v;
  return *p;
}
template <class T> auto t() {
  static const int v = f(0);
  const int *p = &v;
  return *p;
}
template <class T> struct X {
  static const int m;
};
template <class T> const int X<T>::m = f(0);
template <class T> const int vt = f(0);
int early = sizeof(t<int>()) + X<int>::m + vt<int>;
constexpr int f(int i) { return i + (__builtin_is_constant_evaluated() ? 30 : 55); }
int late() { return t<int>() + t<long>() + ns + X<long>::m + vt<long>; }
