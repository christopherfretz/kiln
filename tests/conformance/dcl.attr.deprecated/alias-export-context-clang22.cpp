// [dcl.attr.deprecated]/4, [temp.alias] (WP-4861): at clang compat 22, a
// `[[deprecated]]` member typedef reached through `typename T::X` in an alias
// template directly inside `export` / `export { ... }` warns inside a
// `[[deprecated]]` class, function, or variable initializer, while
// `export namespace EN` inherits the use site and `export` inside a
// `[[deprecated]]` namespace suppresses the warning.
//@ std: c++23
//@ args: -x c++-module
//@ requires: clang>=22
//@ expect: compile-ok
//@ strict-diags
//@ diag: 46:26 warning "'X' is deprecated: dx"
//@ diag: 58:3 note "in instantiation of template type alias 'ET' requested here"
//@ diag: 45:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 48:21 warning "'X' is deprecated: dx"
//@ diag: 59:3 note "in instantiation of template type alias 'EBT' requested here"
//@ diag: 45:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 46:26 warning "'X' is deprecated: dx"
//@ diag: 63:5 note "in instantiation of template type alias 'ET' requested here"
//@ diag: 45:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 48:21 warning "'X' is deprecated: dx"
//@ diag: 64:5 note "in instantiation of template type alias 'EBT' requested here"
//@ diag: 45:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 46:26 warning "'X' is deprecated: dx"
//@ diag: 71:3 note "in instantiation of template type alias 'ET' requested here"
//@ diag: 45:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 48:21 warning "'X' is deprecated: dx"
//@ diag: 72:3 note "in instantiation of template type alias 'EBT' requested here"
//@ diag: 45:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 46:26 warning "'X' is deprecated: dx"
//@ diag: 77:22 note "in instantiation of template type alias 'ET' requested here"
//@ diag: 45:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 46:26 warning "'X' is deprecated: dx"
//@ diag: 78:39 note "in instantiation of template type alias 'ET' requested here"
//@ diag: 45:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 48:21 warning "'X' is deprecated: dx"
//@ diag: 79:39 note "in instantiation of template type alias 'EBT' requested here"
//@ diag: 45:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 46:26 warning "'X' is deprecated: dx"
//@ diag: 84:3 note "in instantiation of template type alias 'ET' requested here"
//@ diag: 45:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 85:6 warning "'EDN' is deprecated: edn"
//@ diag: 53:13 note "'EDN' has been explicitly marked deprecated here"
export module m;
struct S { using X [[deprecated("dx")]] = int; };
export template<class T> using ET = typename T::X;
export {
  template<class T> using EBT = typename T::X;
}
export namespace EN {
  template<class T> using ENT = typename T::X;
}
namespace [[deprecated("edn")]] EDN {
  export template<class T> using EDNT = typename T::X;
}

struct [[deprecated("dd")]] D {
  ET<S> f1;
  EBT<S> f2;
  EN::ENT<S> f3;
  EDN::EDNT<S> f4;
  void mf() {
    ET<S> x1; (void)x1;
    EBT<S> x2; (void)x2;
    EN::ENT<S> x3; (void)x3;
    EDN::EDNT<S> x4; (void)x4;
  }
};

[[deprecated("dg")]] void g() {
  ET<S> x1; (void)x1;
  EBT<S> x2; (void)x2;
  EN::ENT<S> x3; (void)x3;
  EDN::EDNT<S> x4; (void)x4;
}

[[deprecated("dv")]] ET<S> dv1;
[[deprecated("dv")]] int dv2 = sizeof(ET<S>);
[[deprecated("dv")]] int dv3 = sizeof(EBT<S>);
[[deprecated("dv")]] int dv4 = sizeof(EN::ENT<S>);
[[deprecated("dv")]] int dv5 = sizeof(EDN::EDNT<S>);

struct NonDep {
  ET<S> nd1;
  EDN::EDNT<S> nd2;
};
