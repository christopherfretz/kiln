// [class.access]/4, [temp.alias]/2 (WP-4892): discarding delayed deprecation
// diagnostics for an alias template preserves delayed [class.access] checks on
// both namespace-scope and member alias templates.
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang drops delayed access checks on alias templates
//@ skip(gcc): gcc defers non-dependent access checks in alias templates
//@ diag: 26:35 error "'Priv' is a private member of 'P'"
//@ diag: 20:10 note "implicitly declared private here"
//@ diag: 27:35 error "'PrivC' is a private member of 'P'"
//@ diag: 21:28 note "implicitly declared private here"
//@ diag: 28:35 error "'DepPrivC' is a private member of 'P'"
//@ diag: 22:48 note "implicitly declared private here"
//@ diag: 30:37 error "'PrivC' is a private member of 'P'"
//@ diag: 21:28 note "implicitly declared private here"
//@ diag: 31:37 error "'DepPrivC' is a private member of 'P'"
//@ diag: 22:48 note "implicitly declared private here"

class P {
  struct Priv {};
  template<class U> struct PrivC {};
  template<class U> struct [[deprecated("p")]] DepPrivC {};
  friend struct Fr;
};

template<class T> using Bad1 = P::Priv;
template<class T> using Bad2 = P::PrivC<int>;
template<class T> using Bad3 = P::DepPrivC<int>;
struct M {
  template<class T> using Bad4 = P::PrivC<int>;
  template<class T> using Bad5 = P::DepPrivC<int>;
};
struct Fr {
  template<class T> using Ok1 = P::PrivC<int>;
  template<class T> using Ok2 = P::DepPrivC<int>;
};
