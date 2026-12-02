// [dcl.type.class.deduct]/1, [temp.inst]/7 (WP-3861): a variable
// template's deduced class type that fails to deduce is diagnosed at the
// pattern's placeholder when a specialization is named, the instantiation
// note naming the variable template as clang does.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 13:23 error "no viable constructor or deduction guide for deduction of template arguments of 'H2'"
//@ diag: 14:16 note "in instantiation of variable template specialization 'bad' requested here"
//@ diag: 12:27 note "candidate template ignored: could not match 'H2<T>' against 'int'"
//@ diag: 12:27 note "implicit deduction guide declared as 'template <class T> H2(H2<T>) -> H2<T>'"
template <class T> struct H2 { H2(T, T) {} };
template <class T> H2 bad = T{};
int x = sizeof(bad<int>);
