// [dcl.attr.deprecated]/4, [temp.alias] (WP-4861): an alias template directly
// inside a linkage-specification (`extern "C++" { ... }`) substitutes in its
// own declaration context rather than inheriting the use site's `[[deprecated]]`
// context (matching clang's `CheckTemplateIdType`, where `isFileContext()` is
// `TranslationUnit | Namespace` only). A `namespace` nested inside
// `extern "C++"` stays in the caller's context, and an `extern "C++"` block
// inside a `[[deprecated]]` namespace inherits that enclosing namespace's
// deprecation.
//@ std: c++23
//@ expect: compile-ok
//@ strict-diags
//@ diag: 68:41 warning "'depf' is deprecated: df"
//@ diag: 90:3 note "in instantiation of template type alias 'LA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:44 warning "'depf' is deprecated: df"
//@ diag: 92:6 note "in instantiation of template type alias 'NLA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 68:41 warning "'depf' is deprecated: df"
//@ diag: 84:19 note "in instantiation of template type alias 'LA' requested here"
//@ diag: 94:3 note "in instantiation of template type alias 'WrapLA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 83:42 warning "'depf' is deprecated: df"
//@ diag: 86:21 note "in instantiation of template type alias 'Plain' requested here"
//@ diag: 95:3 note "in instantiation of template type alias 'LWrapPlain' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 68:41 warning "'depf' is deprecated: df"
//@ diag: 104:5 note "in instantiation of template type alias 'LA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 68:41 warning "'depf' is deprecated: df"
//@ diag: 96:20 note "in instantiation of template type alias 'LA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 68:41 warning "'depf' is deprecated: df"
//@ diag: 98:5 note "in instantiation of template type alias 'LA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:44 warning "'depf' is deprecated: df"
//@ diag: 100:8 note "in instantiation of template type alias 'NLA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 68:41 warning "'depf' is deprecated: df"
//@ diag: 110:3 note "in instantiation of template type alias 'LA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:44 warning "'depf' is deprecated: df"
//@ diag: 112:6 note "in instantiation of template type alias 'NLA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 68:41 warning "'depf' is deprecated: df"
//@ diag: 116:22 note "in instantiation of template type alias 'LA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 68:41 warning "'depf' is deprecated: df"
//@ diag: 117:39 note "in instantiation of template type alias 'LA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 75:44 warning "'depf' is deprecated: df"
//@ diag: 119:42 note "in instantiation of template type alias 'NLA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 68:41 warning "'depf' is deprecated: df"
//@ diag: 84:19 note "in instantiation of template type alias 'LA' requested here"
//@ diag: 121:39 note "in instantiation of template type alias 'WrapLA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 83:42 warning "'depf' is deprecated: df"
//@ diag: 86:21 note "in instantiation of template type alias 'Plain' requested here"
//@ diag: 122:39 note "in instantiation of template type alias 'LWrapPlain' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 68:41 warning "'depf' is deprecated: df"
//@ diag: 125:3 note "in instantiation of template type alias 'LA' requested here"
//@ diag: 66:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 126:5 warning "'DN' is deprecated: dn"
//@ diag: 78:13 note "'DN' has been explicitly marked deprecated here"
[[deprecated("df")]] int depf(int);
extern "C++" {
  template<class T> using LA = decltype(depf(T()));
  namespace LN {
    template<class T> using LNA = decltype(depf(T()));
  }
}
namespace N {
  extern "C++" {
    template<class T> using NLA = decltype(depf(T()));
  }
}
namespace [[deprecated("dn")]] DN {
  extern "C++" {
    template<class T> using DNA = decltype(depf(T()));
  }
}
template<class T> using Plain = decltype(depf(T()));
template<class T> using WrapLA = LA<T>;
extern "C++" {
  template<class T> using LWrapPlain = Plain<T>;
}

struct [[deprecated("dd")]] D {
  LA<int> f1;
  LN::LNA<int> f2;
  N::NLA<int> f3;
  DN::DNA<int> f4;
  WrapLA<int> f5;
  LWrapPlain<int> f6;
  int dmi = sizeof(LA<int>);
  void mf() {
    LA<int> x1; (void)x1;
    LN::LNA<int> x2; (void)x2;
    N::NLA<int> x3; (void)x3;
    DN::DNA<int> x4; (void)x4;
  }
  struct Nested {
    LA<int> nf1;
    LN::LNA<int> nf2;
  };
};

[[deprecated("dg")]] void g() {
  LA<int> x1; (void)x1;
  LN::LNA<int> x2; (void)x2;
  N::NLA<int> x3; (void)x3;
  DN::DNA<int> x4; (void)x4;
}

[[deprecated("dv")]] LA<int> dv1;
[[deprecated("dv")]] int dv2 = sizeof(LA<int>);
[[deprecated("dv")]] int dv3 = sizeof(LN::LNA<int>);
[[deprecated("dv")]] int dv4 = sizeof(N::NLA<int>);
[[deprecated("dv")]] int dv5 = sizeof(DN::DNA<int>);
[[deprecated("dv")]] int dv6 = sizeof(WrapLA<int>);
[[deprecated("dv")]] int dv7 = sizeof(LWrapPlain<int>);

struct NonDep {
  LA<int> nd1;
  DN::DNA<int> nd2;
};
