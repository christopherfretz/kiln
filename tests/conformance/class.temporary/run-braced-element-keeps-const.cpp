// [dcl.init.general]/16.6.1, [expr.type.conv]/2: `CC{C{}}` has the type
// written, `const C`, also when its element initializes the object itself
// (WP-6087): the overload for `const` is called.
//@ expect: run
//@ std: c++17
struct C {
  int n;
  C(int v = 0) : n(v) {}
  C(const C &o) : n(o.n) {}
  ~C() {}
  int m() { return 1; }
  int m() const { return 2; }
};
typedef const C CC;
int by_ref(C &&) { return 1; }
int by_ref(const C &&) { return 2; }
template <class T> constexpr bool is_const = false;
template <class T> constexpr bool is_const<const T> = true;
static_assert(is_const<decltype(CC{C{}})>);
static_assert(is_const<decltype(CC{(C{})})>);
static_assert(!is_const<decltype(C{CC{}})>);
template <class T> int instantiated() { return T{C{}}.m() * 10 + by_ref(T{(C{})}); }
int main() {
  if (CC{C{}}.m() != 2 || CC{(C{})}.m() != 2 || CC(C{}).m() != 2) return 1;
  if (by_ref(CC{C{}}) != 2 || by_ref(CC{(C{})}) != 2) return 2;
  if (C{CC{}}.m() != 1 || by_ref(C{CC{}}) != 1) return 3;
  if (instantiated<C>() != 11 || instantiated<const C>() != 22) return 4;
}
