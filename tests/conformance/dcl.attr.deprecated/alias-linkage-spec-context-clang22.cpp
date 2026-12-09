// [dcl.attr.deprecated]/4, [temp.alias] (WP-4861): at clang compat 22, a
// `[[deprecated]]` member typedef reached through `typename T::X` in an alias
// template directly inside `extern "C++" { ... }` warns even when used inside
// a `[[deprecated]]` class, function, or variable initializer, while
// `namespace` inside `extern "C++"` inherits the use site and `extern "C++"`
// inside a `[[deprecated]]` namespace suppresses the warning.
//@ std: c++23
//@ requires: clang>=22
//@ expect: compile-ok
//@ strict-diags
//@ diag: 45:21 warning "'X' is deprecated: dx"
//@ diag: 62:3 note "in instantiation of template type alias 'LT' requested here"
//@ diag: 43:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 52:23 warning "'X' is deprecated: dx"
//@ diag: 64:6 note "in instantiation of template type alias 'NLT' requested here"
//@ diag: 43:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 45:21 warning "'X' is deprecated: dx"
//@ diag: 67:5 note "in instantiation of template type alias 'LT' requested here"
//@ diag: 43:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 52:23 warning "'X' is deprecated: dx"
//@ diag: 69:8 note "in instantiation of template type alias 'NLT' requested here"
//@ diag: 43:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 45:21 warning "'X' is deprecated: dx"
//@ diag: 75:3 note "in instantiation of template type alias 'LT' requested here"
//@ diag: 43:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 52:23 warning "'X' is deprecated: dx"
//@ diag: 77:6 note "in instantiation of template type alias 'NLT' requested here"
//@ diag: 43:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 45:21 warning "'X' is deprecated: dx"
//@ diag: 81:22 note "in instantiation of template type alias 'LT' requested here"
//@ diag: 43:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 45:21 warning "'X' is deprecated: dx"
//@ diag: 82:39 note "in instantiation of template type alias 'LT' requested here"
//@ diag: 43:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 52:23 warning "'X' is deprecated: dx"
//@ diag: 84:42 note "in instantiation of template type alias 'NLT' requested here"
//@ diag: 43:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 45:21 warning "'X' is deprecated: dx"
//@ diag: 88:3 note "in instantiation of template type alias 'LT' requested here"
//@ diag: 43:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 89:5 warning "'DN' is deprecated: dn"
//@ diag: 55:13 note "'DN' has been explicitly marked deprecated here"
struct S { using X [[deprecated("dx")]] = int; };
extern "C++" {
  template<class T> using LT = typename T::X;
  namespace LN {
    template<class T> using LNT = typename T::X;
  }
}
namespace N {
  extern "C++" {
    template<class T> using NLT = typename T::X;
  }
}
namespace [[deprecated("dn")]] DN {
  extern "C++" {
    template<class T> using DNT = typename T::X;
  }
}

struct [[deprecated("dd")]] D {
  LT<S> f1;
  LN::LNT<S> f2;
  N::NLT<S> f3;
  DN::DNT<S> f4;
  void mf() {
    LT<S> x1; (void)x1;
    LN::LNT<S> x2; (void)x2;
    N::NLT<S> x3; (void)x3;
    DN::DNT<S> x4; (void)x4;
  }
};

[[deprecated("dg")]] void g() {
  LT<S> x1; (void)x1;
  LN::LNT<S> x2; (void)x2;
  N::NLT<S> x3; (void)x3;
  DN::DNT<S> x4; (void)x4;
}

[[deprecated("dv")]] LT<S> dv1;
[[deprecated("dv")]] int dv2 = sizeof(LT<S>);
[[deprecated("dv")]] int dv3 = sizeof(LN::LNT<S>);
[[deprecated("dv")]] int dv4 = sizeof(N::NLT<S>);
[[deprecated("dv")]] int dv5 = sizeof(DN::DNT<S>);

struct NonDep {
  LT<S> nd1;
  DN::DNT<S> nd2;
};
