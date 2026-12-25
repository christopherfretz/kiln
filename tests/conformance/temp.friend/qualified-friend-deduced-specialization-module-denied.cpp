// [temp.friend]/1.2 (WP-5992): qualified friends that name a specialization
// of a function template by deduction, read from a module, give
// no access to another function template.
//@ expect: compile-fail
//@ std: c++20
//@ module: qfds=Inputs/qualified-friend-deduced-specialization.cppm
//@ strict-diags
//@ diag: 18:52 error "'n' is a private member of 'N<int>'"
//@ diag: 17:43 error "'m' is a private member of 'S'"
//@ diag: 25:16 note "in instantiation of function template specialization 'acme::g<S>' requested here"
//@ diag: 17:43 error "'m' is a private member of 'D<int>'"
//@ diag: 25:29 note "in instantiation of function template specialization 'acme::g<D<int>>' requested here"
//@ diag: 17:43 error "'m' is a private member of 'E<int>'"
//@ diag: 25:42 note "in instantiation of function template specialization 'acme::g<E<int>>' requested here"
import qfds;
namespace acme {
template <class T> int g(T &t) { return t.m; }
template <class T> int other(T &) { return N<int>::n; }
} // namespace acme
int use() {
  S s;
  D<int> d;
  E<int> e;
  A a;
  return acme::g(s) + acme::g(d) + acme::g(e) + acme::other(a);
}
