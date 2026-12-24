// Variables of static and thread storage whose initializer calls a
// `constexpr` function defined only after them (WP-5584): not
// constant-initialized, decided at the declaration. Here are the forms clang
// initializes dynamically too: it emits them where they are declared (`ns`,
// `ext`, `plain`, `X<int>::m`, `vt<int>`, the static local of `g`), or they are
// internal in a namespace (`N::s`). The instantiations of `X` and `vt` share one
// initializer: the `<int>` ones come before `f` is defined, the `<long>` ones
// after, where the initializer is constant (30), as in `t<long>`. A destructor
// made `constexpr` by a later definition is registered (`d`).
// A variable that clang emits later, at the end of its namespace or of the
// unit, it folds there; kiln does so only if other object files can define it
// too, and g++ never (WP-5804, docs/status/deviations.md). Those forms are in
// crates/kiln_driver/tests/late_definition_init/table.txt with both answers
// (`block_01`, `block_04`, `block_17`, `btw_auto_const`), and with the run
// results and the recorded words of all forms.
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
int early = X<int>::m + vt<int>;
namespace N {
constexpr int h(int);
static int s = h(0);
constexpr int h(int i) { return i + (__builtin_is_constant_evaluated() ? 30 : 55); }
} // namespace N
constexpr int f(int i) { return i + (__builtin_is_constant_evaluated() ? 30 : 55); }
int late() { return N::s + t<long>() + ns + X<long>::m + vt<long>; }
