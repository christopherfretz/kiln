// [temp.explicit]/10, [temp.spec.general]/5, WP-3974: a member class instantiation covers its defined members.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 22:1 error "duplicate explicit instantiation of 'N'"
//@ diag: 21:25 note "previous explicit instantiation is here"
//@ diag: 23:26 error "duplicate explicit instantiation of 'h'"
//@ diag: 21:25 note "previous explicit instantiation is here"
//@ diag: 24:1 error "duplicate explicit instantiation of 'M'"
//@ diag: 21:25 note "previous explicit instantiation is here"
//@ diag: 27:28 error "duplicate explicit instantiation of 'h'"
//@ diag: 25:29 note "previous explicit instantiation is here"
//@ diag: 27:28 error "duplicate explicit instantiation of 'M'"
//@ diag: 26:31 note "previous explicit instantiation is here"
template<class T> struct A {
  struct N {
    void h() {}
    struct M {};
  };
};
template struct A<int>::N;
template struct A<int>::N;
template void A<int>::N::h();
template struct A<int>::N::M;
template void A<double>::N::h();
template struct A<double>::N::M;
template struct A<double>::N;
