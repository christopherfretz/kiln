// Two separate explicit instantiation definitions still conflict
// when the template contains a redeclared member class (WP-4034).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 14:17 error "duplicate explicit instantiation of 'Twice<int>'"
//@ diag: 13:17 note "previous explicit instantiation is here"

template<class T> struct Twice {
  struct Inv;
  struct Inv {};
};
template struct Twice<int>;
template struct Twice<int>;
