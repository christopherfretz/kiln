// Variables of static and thread storage whose initializer calls a
// `constexpr` function defined only after them (WP-5584): not
// constant-initialized, decided at the declaration. A variable clang emits
// where it is declared is initialized dynamically (`ns`, `ext`, `plain`,
// `X<int>::m`, `vt<int>`, the static local of `g`); one inside a namespace
// is emitted when the namespace ends and folded there outside a constant
// context (`N::v`, 55), unless it is internal or inline (`N::s`); one that
// is deferred to the end of the unit is folded there (`t<int>`'s static
// local). The instantiations of `t`, `X` and `vt` share one initializer:
// the `<int>` ones come before `f` is defined, the `<long>` ones after,
// where the initializer is constant (30). A destructor made `constexpr` by a
// later definition is registered (`d`). Run results and the recorded words:
// crates/kiln_driver/tests/late_definition_init.rs.
constexpr int f(int);
static const int ns = f(1);
extern const int ext;
const int ext = f(2);
int plain = f(3);
struct D {
  int x = 1;
  constexpr ~D();
};
D d;
constexpr D::~D() {}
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
namespace N {
constexpr int h(int);
int v = h(0);
static int s = h(0);
double real = h(1);
int &local() {
  static int l = h(0);
  return l;
}
constexpr int h(int i) { return i + (__builtin_is_constant_evaluated() ? 30 : 55); }
} // namespace N
constexpr int f(int i) { return i + (__builtin_is_constant_evaluated() ? 30 : 55); }
int late() { return N::s + t<int>() + t<long>() + ns + X<long>::m + vt<long>; }
