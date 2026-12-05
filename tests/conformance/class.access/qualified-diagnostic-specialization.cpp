// [class.access] The declaring class keeps its enclosing template arguments (WP-4578).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 17:53 error "'hidden' is a private member of 'N::Outer<int>::Inner<>'"
//@ diag: 13:46 note "implicitly declared private here"
//@ diag: 14:39 error "'hidden' is a private member of 'N::Outer<int>::Inner<>'"
//@ diag: 19:9 note "in instantiation of member function 'N::Outer<int>::inside' requested here"
//@ diag: 13:46 note "implicitly declared private here"

namespace N {
template<class T> struct Outer {
  template<class U = char> class Inner { int hidden; };
  void inside(Inner<> &value) { value.hidden = 1; }
};
}
void outside(N::Outer<int>::Inner<> &value) { value.hidden = 1; }
void instantiate(N::Outer<int> &outer, N::Outer<int>::Inner<> &value) {
  outer.inside(value);
}
