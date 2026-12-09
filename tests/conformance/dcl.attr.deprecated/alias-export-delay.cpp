// [dcl.attr.deprecated]/4, [temp.alias] (WP-4835): only alias templates
// directly in translation-unit or namespace scope (`TranslationUnit |
// Namespace`, matching clang `DeclContext::isFileContext`) inherit a
// non-function declaration deprecation delay point. An alias template directly
// inside an `Export` declaration (`export template<...> using ...;` or
// `export { template<...> using ...; }`) does not delay — it emits immediately
// with the alias instantiation note on fields and still warns on
// `[[deprecated]]` declarators — whereas `export namespace EN { ... }` places
// the alias in `Namespace` scope and does delay.
//@ std: c++20
//@ args: -x c++-module
//@ expect: compile-ok
//@ strict-diags
//@ diag: 30:46 warning "'depf' is deprecated: df"
//@ diag: 38:3 note "in instantiation of template type alias 'DE' requested here"
//@ diag: 29:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 32:42 warning "'depf' is deprecated: df"
//@ diag: 39:3 note "in instantiation of template type alias 'DEB' requested here"
//@ diag: 29:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 35:42 warning "'depf' is deprecated: df"
//@ diag: 29:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 30:46 warning "'depf' is deprecated: df"
//@ diag: 42:22 note "in instantiation of template type alias 'DE' requested here"
//@ diag: 29:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 32:42 warning "'depf' is deprecated: df"
//@ diag: 43:22 note "in instantiation of template type alias 'DEB' requested here"
//@ diag: 29:3 note "'depf' has been explicitly marked deprecated here"
export module m;
[[deprecated("df")]] int depf(int);
export template<class T> using DE = decltype(depf(T()));
export {
  template<class T> using DEB = decltype(depf(T()));
}
export namespace EN {
  template<class T> using DEN = decltype(depf(T()));
}
struct U {
  DE<int> m1;
  DEB<int> m2;
  EN::DEN<int> m3;
};
[[deprecated("dv")]] DE<int> dv1;
[[deprecated("dv")]] DEB<int> dv2;
[[deprecated("dv")]] EN::DEN<int> dv3;
