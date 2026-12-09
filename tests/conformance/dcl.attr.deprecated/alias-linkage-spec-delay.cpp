// [dcl.attr.deprecated]/4, [temp.alias] (WP-4835): only alias templates
// directly in translation-unit or namespace scope (`TranslationUnit |
// Namespace`, matching clang `DeclContext::isFileContext`) inherit a
// non-function declaration deprecation delay point. An alias template directly
// inside a `LinkageSpec` (`extern "C++" { ... }`) does not delay — it emits
// immediately with the alias instantiation note on fields and still warns on
// `[[deprecated]]` declarators — whereas a `namespace` nested inside
// `extern "C++" { ... }` does delay.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
//@ diag: 30:41 warning "'depf' is deprecated: df"
//@ diag: 42:3 note "in instantiation of template type alias 'DL' requested here"
//@ diag: 28:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 32:44 warning "'depf' is deprecated: df"
//@ diag: 28:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 37:44 warning "'depf' is deprecated: df"
//@ diag: 44:6 note "in instantiation of template type alias 'DNL' requested here"
//@ diag: 28:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 39:41 warning "'depf' is deprecated: df"
//@ diag: 28:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 30:41 warning "'depf' is deprecated: df"
//@ diag: 47:22 note "in instantiation of template type alias 'DL' requested here"
//@ diag: 28:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 37:44 warning "'depf' is deprecated: df"
//@ diag: 49:25 note "in instantiation of template type alias 'DNL' requested here"
//@ diag: 28:3 note "'depf' has been explicitly marked deprecated here"
[[deprecated("df")]] int depf(int);
extern "C++" {
  template<class T> using DL = decltype(depf(T()));
  namespace LN {
    template<class T> using DLN = decltype(depf(T()));
  }
}
namespace N {
  extern "C++" {
    template<class T> using DNL = decltype(depf(T()));
  }
  template<class T> using DN = decltype(depf(T()));
}
struct U {
  DL<int> m1;
  LN::DLN<int> m2;
  N::DNL<int> m3;
  N::DN<int> m4;
};
[[deprecated("dv")]] DL<int> dv1;
[[deprecated("dv")]] LN::DLN<int> dv2;
[[deprecated("dv")]] N::DNL<int> dv3;
[[deprecated("dv")]] N::DN<int> dv4;
