// [dcl.attr.deprecated]/4, [temp.alias] (WP-4850, known gap WP-4903): block-
// scope and `for`-init declarations starting with leading type-specifier
// keywords such as `int`, `char`, `bool`, `double`, `void`, or `struct` are
// not yet delayed in function scope, so Kiln currently emits an extra
// `'in instantiation of template type alias'` note that Clang omits. This test
// pins the current behavior until WP-4903 addresses those declarations.
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): known gap (WP-4903): clang omits the alias note on int/char/bool/double/void/struct-led block and for-init declarations
//@ diag: 33:38 warning "'depf' is deprecated: df"
//@ diag: 36:16 note "in instantiation of template type alias 'D' requested here"
//@ diag: 32:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 33:38 warning "'depf' is deprecated: df"
//@ diag: 37:17 note "in instantiation of template type alias 'D' requested here"
//@ diag: 32:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 33:38 warning "'depf' is deprecated: df"
//@ diag: 38:17 note "in instantiation of template type alias 'D' requested here"
//@ diag: 32:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 33:38 warning "'depf' is deprecated: df"
//@ diag: 39:19 note "in instantiation of template type alias 'D' requested here"
//@ diag: 32:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 33:38 warning "'depf' is deprecated: df"
//@ diag: 40:25 note "in instantiation of template type alias 'D' requested here"
//@ diag: 32:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 33:38 warning "'depf' is deprecated: df"
//@ diag: 41:11 note "in instantiation of template type alias 'D' requested here"
//@ diag: 32:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 33:38 warning "'depf' is deprecated: df"
//@ diag: 42:21 note "in instantiation of template type alias 'D' requested here"
//@ diag: 32:3 note "'depf' has been explicitly marked deprecated here"

[[deprecated("df")]] int depf(int);
template<class T> using D = decltype(depf(T()));

void fn() {
  int a[sizeof(D<int>)];
  char b[sizeof(D<int>)];
  bool c[sizeof(D<int>)];
  double d[sizeof(D<int>)];
  struct LS {} e[sizeof(D<int>)];
  void lf(D<int>);
  for (int i[sizeof(D<int>)];;) break;
}
