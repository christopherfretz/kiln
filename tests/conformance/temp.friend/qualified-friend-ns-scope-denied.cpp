// [basic.lookup.unqual]/6, [dcl.type.elab]/4: when `acme::MB` already exists,
// `friend int ::acme::fs<>(struct MB *);` (and the template / non-template
// forms) finds `acme::MB` in the qualifier namespace `acme` and therefore
// befriends `acme::fs<acme::MB>`, NOT `acme::fs<legacy::MB>`. Calling `fs` with
// `legacy::MB *` (or accessing private members from the `legacy::MB *`
// overload) must be denied. Matches C++23 and GCC 16 (standard-over-clang).
// WP-3868.
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang 19/22 do not enter namespace declarator scope for qualified friends per C++23 [basic.lookup.unqual]/6
//@ diag: 36:12 error "'secret' is a private member of '"
//@ diag: 40 note "in instantiation of function template specialization 'acme1::fs<legacy1::MB>' requested here"
//@ diag: 29:7 note "declared private here"
//@ diag: 62:12 error "'secret' is a private member of '"
//@ diag: 55:7 note "declared private here"
//@ diag: 92:12 error "'secret' is a private member of '"
//@ diag: 85:7 note "declared private here"

namespace acme1 {
struct MB {};
template <class T> int fs(T *);
} // namespace acme1
namespace legacy1 {
struct A {
  friend struct MB;
  friend int ::acme1::fs<>(struct MB *);

private:
  int secret = 1;
};
struct MB {};
} // namespace legacy1
namespace acme1 {
template <class T> int fs(T *) {
  legacy1::A a;
  return a.secret;
}
} // namespace acme1
int ok1 = acme1::fs((acme1::MB *)nullptr);
int bad1 = acme1::fs((legacy1::MB *)nullptr);

namespace legacy2 {
struct MB;
}
namespace acme2 {
struct MB {};
template <class T> int g(T, legacy2::MB *);
template <class T> int g(T, acme2::MB *);
} // namespace acme2
namespace legacy2 {
struct A {
  template <class T> friend int ::acme2::g(T, struct MB *);

private:
  int secret = 2;
};
struct MB {};
} // namespace legacy2
namespace acme2 {
template <class T> int g(T, legacy2::MB *) {
  legacy2::A a;
  return a.secret;
}
template <class T> int g(T, acme2::MB *) {
  legacy2::A a;
  return a.secret;
}
} // namespace acme2
int ok2 = acme2::g(1, (acme2::MB *)nullptr);
int bad2 = acme2::g(1, (legacy2::MB *)nullptr);

namespace legacy3 {
struct MB;
}
namespace acme3 {
struct MB {};
int h(legacy3::MB *);
int h(acme3::MB *);
} // namespace acme3
namespace legacy3 {
struct A {
  friend int ::acme3::h(struct MB *);

private:
  int secret = 3;
};
struct MB {};
} // namespace legacy3
namespace acme3 {
int h(legacy3::MB *) {
  legacy3::A a;
  return a.secret;
}
int h(acme3::MB *) {
  legacy3::A a;
  return a.secret;
}
} // namespace acme3
