// [basic.scope.pdecl]/7, [dcl.type.elab]/4, [basic.lookup.unqual]:
// `friend int ::acme::fs<>(struct MB*);` inside `legacy::A` befriends
// `acme::fs<legacy::MB>`, NOT `acme::fs<acme::MB>`. Calling `acme::fs` with
// `acme::MB *` must therefore be denied access to `legacy::A::secret` (both
// with and without a prior `friend struct MB;`). WP-3868.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 30:12 error "'secret' is a private member of '"
//@ diag: 35 note "in instantiation of function template specialization 'acme::fs<acme::MB>' requested here"
//@ diag: 23:7 note "declared private here"
//@ diag: 52:12 error "'secret' is a private member of '"
//@ diag: 57 note "in instantiation of function template specialization 'acme2::fs<acme2::MB>' requested here"
//@ diag: 45:7 note "declared private here"
namespace acme {
template <class T> int fs(T *);
}
namespace legacy {
struct A {
  friend struct MB;
  friend int ::acme::fs<>(struct MB *);

private:
  int secret = 1;
};
struct MB {};
} // namespace legacy
namespace acme {
template <class T> int fs(T *) {
  legacy::A a;
  return a.secret;
}
struct MB;
} // namespace acme
int ok1 = acme::fs((legacy::MB *)nullptr);
int bad1 = acme::fs((acme::MB *)nullptr);

namespace acme2 {
template <class T> int fs(T *);
}
namespace legacy2 {
struct A {
  friend int ::acme2::fs<>(struct MB *);

private:
  int secret = 2;
};
struct MB {};
} // namespace legacy2
namespace acme2 {
template <class T> int fs(T *) {
  legacy2::A a;
  return a.secret;
}
struct MB;
} // namespace acme2
int ok2 = acme2::fs((legacy2::MB *)nullptr);
int bad2 = acme2::fs((acme2::MB *)nullptr);
