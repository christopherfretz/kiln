// Qualified dependent call forms (spec/ast.md §18.12.2, WP-3719):
// - `N::f(t)` / `::gf(t)` naming one non-template function: resolved at the
//   definition (`DeclRefExpr`), no found set; through `using M::u_f;`, `found=`
//   records the using-shadow.
// - `N::g(t)`, `N::ft(t)`, `N::ov(t)`, `N::h<T>(v)`, `N::h<int>(t)`,
//   `N::template h<T>(v)`, and their global `::` counterparts: an
//   `UnresolvedLookupExpr` without ADL (`def=n` without `+adl`, `how=Qualified`)
//   with a closed found set; through `using M::...;`, each imported element
//   records its using-shadow in `found=`.
// - `T::f(t)`, `B<T>::f(t)` (`DependentScopeDeclRefExpr`) and
//   `this->B<T>::mf(t)` (`CXXDependentScopeMemberExpr`): dependent qualifier,
//   no found set (`None`).
//@ written-refs: found-qualified-calls.refs
namespace M {
void u_f(int);
void u_g(int);
void u_g(long);
template <class T> void u_ft(T);
void u_ov(int);
template <class T> void u_ov(T);
template <class T> void u_ho(T);
template <class T, class U> void u_ho(T, U);
template <class T> void u_mix(T);
} // namespace M

namespace N {
void f(int);
void g(int);
void g(long);
template <class T> void ft(T);
void ov(int);
template <class T> void ov(T);
template <class T> void h(T);
template <class T> void ho(T);
template <class T, class U> void ho(T, U);

using M::u_f;
using M::u_g;
using M::u_ft;
using M::u_ov;
using M::u_ho;
using M::u_mix;
void u_mix(int);
} // namespace N

void gf(int);
void gg(int);
void gg(long);
template <class T> void gft(T);
template <class T> void gh(T);
template <class T> void gho(T);
template <class T, class U> void gho(T, U);

template <class T> struct B {
  static void f(T);
  void mf(T);
};

template <class T> void calls(T t, int v) {
  N::f(t);
  N::g(t);
  N::ft(t);
  N::ov(t);
  N::h<T>(v);
  N::ho<T>(v);
  N::h<int>(t);
  N::ho<int>(t);
  N::template h<T>(v);
  N::template ho<T>(v);
  N::template h<int>(t);
  ::gf(t);
  ::gg(t);
  ::gft(t);
  ::gh<T>(t);
  ::gh<T>(v);
  ::gh<int>(t);
  ::gho<T>(t);
  ::gho<int>(t);
  T::f(t);
  B<T>::f(t);
  N::u_f(t);
  N::u_g(t);
  N::u_ft(t);
  N::u_ov(t);
  N::u_mix(t);
  N::u_ft<T>(v);
  N::u_ft<int>(t);
  N::u_ho<T>(v);
  N::u_ho<int>(t);
}

template <class T> struct D : B<T> {
  void m(T t) {
    B<T>::f(t);
    T::f(t);
    this->B<T>::mf(t);
  }
};

struct Arg {
  Arg(int);
  operator int() const;
  static void f(Arg);
};

void use() {
  calls(Arg{0}, 1);
  D<Arg>{}.m(Arg{0});
}
