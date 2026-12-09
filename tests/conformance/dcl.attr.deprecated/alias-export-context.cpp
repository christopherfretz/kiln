// [dcl.attr.deprecated]/4, [temp.alias] (WP-4861): an alias template directly
// inside an `export` declaration (`export template<...> using ...;` or
// `export { ... }`) substitutes in its own `Export` context rather than
// inheriting a `[[deprecated]]` use site, while `export namespace EN { ... }`
// stays in the caller's context and `export` inside a `[[deprecated]]`
// namespace suppresses the warning.
//@ std: c++23
//@ args: -x c++-module
//@ expect: compile-ok
//@ strict-diags
//@ diag: 45:46 warning "'depf' is deprecated: df"
//@ diag: 60:3 note "in instantiation of template type alias 'EA' requested here"
//@ diag: 44:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 47:42 warning "'depf' is deprecated: df"
//@ diag: 61:3 note "in instantiation of template type alias 'EBA' requested here"
//@ diag: 44:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 45:46 warning "'depf' is deprecated: df"
//@ diag: 66:5 note "in instantiation of template type alias 'EA' requested here"
//@ diag: 44:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 47:42 warning "'depf' is deprecated: df"
//@ diag: 67:5 note "in instantiation of template type alias 'EBA' requested here"
//@ diag: 44:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 45:46 warning "'depf' is deprecated: df"
//@ diag: 74:3 note "in instantiation of template type alias 'EA' requested here"
//@ diag: 44:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 47:42 warning "'depf' is deprecated: df"
//@ diag: 75:3 note "in instantiation of template type alias 'EBA' requested here"
//@ diag: 44:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 45:46 warning "'depf' is deprecated: df"
//@ diag: 80:22 note "in instantiation of template type alias 'EA' requested here"
//@ diag: 44:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 45:46 warning "'depf' is deprecated: df"
//@ diag: 81:39 note "in instantiation of template type alias 'EA' requested here"
//@ diag: 44:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 47:42 warning "'depf' is deprecated: df"
//@ diag: 82:39 note "in instantiation of template type alias 'EBA' requested here"
//@ diag: 44:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 45:46 warning "'depf' is deprecated: df"
//@ diag: 87:3 note "in instantiation of template type alias 'EA' requested here"
//@ diag: 44:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 88:6 warning "'EDN' is deprecated: edn"
//@ diag: 52:13 note "'EDN' has been explicitly marked deprecated here"
export module m;
[[deprecated("df")]] int depf(int);
export template<class T> using EA = decltype(depf(T()));
export {
  template<class T> using EBA = decltype(depf(T()));
}
export namespace EN {
  template<class T> using ENA = decltype(depf(T()));
}
namespace [[deprecated("edn")]] EDN {
  export template<class T> using EDNA = decltype(depf(T()));
  export {
    template<class T> using EDNBA = decltype(depf(T()));
  }
}

struct [[deprecated("dd")]] D {
  EA<int> f1;
  EBA<int> f2;
  EN::ENA<int> f3;
  EDN::EDNA<int> f4;
  EDN::EDNBA<int> f5;
  void mf() {
    EA<int> x1; (void)x1;
    EBA<int> x2; (void)x2;
    EN::ENA<int> x3; (void)x3;
    EDN::EDNA<int> x4; (void)x4;
  }
};

[[deprecated("dg")]] void g() {
  EA<int> x1; (void)x1;
  EBA<int> x2; (void)x2;
  EN::ENA<int> x3; (void)x3;
  EDN::EDNA<int> x4; (void)x4;
}

[[deprecated("dv")]] EA<int> dv1;
[[deprecated("dv")]] int dv2 = sizeof(EA<int>);
[[deprecated("dv")]] int dv3 = sizeof(EBA<int>);
[[deprecated("dv")]] int dv4 = sizeof(EN::ENA<int>);
[[deprecated("dv")]] int dv5 = sizeof(EDN::EDNA<int>);

struct NonDep {
  EA<int> nd1;
  EDN::EDNA<int> nd2;
};
