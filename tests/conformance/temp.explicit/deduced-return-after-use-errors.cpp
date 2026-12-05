// [temp.explicit]/7, [dcl.spec.auto.general]/13 (WP-4440): after a function
// template specialization's deduced return type is already deduced, an explicit
// instantiation writing the deduced concrete type or a different placeholder
// still fails to match against the declared placeholder return type.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++23
//@ diag: 15:14 error "explicit instantiation of 'plain' does not refer to a function template, variable template, member function, member class, or static data member"
//@ diag: 13:25 note "candidate template ignored: could not match 'auto (int)' against 'int (int)'"
//@ diag: 19:15 error "explicit instantiation of 'da' does not refer to a function template, variable template, member function, member class, or static data member"
//@ diag: 17:35 note "candidate template ignored: could not match 'decltype(auto) (int)' against 'auto (int)'"

template <class T> auto plain(T x) { return x + 1; }
int u1() { return plain(1); }
template int plain<int>(int);

template <class T> decltype(auto) da(T x) { return x + 1; }
int u2() { return da(1); }
template auto da<int>(int);
