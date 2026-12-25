// [temp.dep.constexpr]/2, [temp.arg.nontype]: a static data member of a
// class template with an initializer in its class, or a member of a class
// that is no template, is not value-dependent. So an argument of a
// type-constraint that reads it is checked where it is written, also when
// nothing uses the template (WP-6030). clang 19 and 22 agree.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 27:15 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 28:11 error "non-type template argument evaluates to 301, which cannot be narrowed to type 'char'"
//@ diag: 29:15 error "non-type template argument evaluates to 302, which cannot be narrowed to type 'char'"
//@ diag: 30:15 error "non-type template argument is not a constant expression"
//@ diag: 30:15 note "initializer of 'late' is unknown"
//@ diag: 20:20 note "declared here"
template <class T, char N> concept C = sizeof(T) >= N;
struct Plain {
  static const int good = 1;
  // Not dependent: its value is not known at the use.
  template <class T> struct Member;
  static const int late;
};
template <class Z> struct M {
  static const int k = 300;
  static constexpr int c = 301;
  inline static const int i = 302;
  static const int none;
  template <C<k> T> int head(T);
  int f(C<c> auto);
  template <C<i> T> struct Class;
  template <C<Plain::late> T> int g(T);
  template <C<none> T> int waits(T);
  template <C<Plain::good> T> int fits(T);
};
