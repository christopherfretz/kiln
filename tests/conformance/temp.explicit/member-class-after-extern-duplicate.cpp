// [temp.explicit]/10, WP-3974: an explicit definition after extern instantiates the members
// of a class that is already complete. Repeating it duplicates those members.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 15:25 error "duplicate explicit instantiation of 'h'"
//@ diag: 13:32 note "previous explicit instantiation is here"
//@ diag: 15:25 error "duplicate explicit instantiation of 'M'"
//@ diag: 13:32 note "previous explicit instantiation is here"
template<class T> struct B {
  struct N { void h() {} struct M {}; };
};
extern template struct B<int>::N;
template struct B<int>::N;
template struct B<int>::N;
