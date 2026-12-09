// [dcl.attr.deprecated]/4, [temp.alias] (WP-4861, WP-4854): at clang compat 22,
// a `[[deprecated]]` in-class static data member initializer suppresses a
// deprecated use only while every active template frame is delayable. Uses
// reached while substituting a dependent alias template that is a class
// member or sits directly inside `extern "C++"` still warn, as clang 22 does;
// non-dependent alias templates and a dependent namespace-scope alias template
// stay suppressed. The clang 19 expectations are in
// static-member-init-alias-frame-clang19.cpp.
//@ std: c++23
//@ requires: clang>=22
//@ expect: compile-ok
//@ strict-diags
//@ diag: 47:42 warning "'depf' is deprecated"
//@ diag: 48:50 note "in instantiation of template type alias 'MA' requested here"
//@ diag: 26:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 51:22 warning "'X' is deprecated: dx"
//@ diag: 52:50 note "in instantiation of template type alias 'MB' requested here"
//@ diag: 28:19 note "'X' has been explicitly marked deprecated here"
//@ diag: 59:40 warning "'depf' is deprecated"
//@ diag: 63:50 note "in instantiation of template type alias 'LA' requested here"
//@ diag: 26:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 60:20 warning "'X' is deprecated: dx"
//@ diag: 66:50 note "in instantiation of template type alias 'LB' requested here"
//@ diag: 28:19 note "'X' has been explicitly marked deprecated here"
struct [[deprecated]] Old {};
[[deprecated]] int depf(int);
struct H {
  typedef int X [[deprecated("dx")]];
};

// The reviewer's repro: non-dependent alias templates (member, and inside
// `extern "C++"`) used in a `[[deprecated]]` static member initializer.
struct SA {
  template <class T> using MA = Old;
  [[deprecated]] static constexpr int v = sizeof(MA<int>);
};
extern "C++" {
template <class T> using LOld = Old;
}
struct SB {
  [[deprecated]] static constexpr int v = sizeof(LOld<int>);
};

// Dependent alias templates: the deprecated use is reached only while
// substituting the alias, inside the deprecated member's initializer.
struct S1 {
  template <class T> using MA = decltype(depf(T()));
  [[deprecated]] static constexpr int v = sizeof(MA<int>);
};
struct S2 {
  template <class T> using MB = typename T::X;
  [[deprecated]] static constexpr int v = sizeof(MB<H>);
};
template <class T> using NA = decltype(depf(T()));
struct S3 {
  [[deprecated]] static constexpr int v = sizeof(NA<int>);
};
extern "C++" {
template <class T> using LA = decltype(depf(T()));
template <class T> using LB = typename T::X;
}
struct S4 {
  [[deprecated]] static constexpr int v = sizeof(LA<int>);
};
struct S5 {
  [[deprecated]] static constexpr int v = sizeof(LB<H>);
};

int main() { return 0; }
