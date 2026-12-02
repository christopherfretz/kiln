// [temp.point], WP-3974: an explicit definition keeps the first member point of instantiation.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 16:23 error "duplicate explicit instantiation of 'h'"
//@ diag: 14:30 note "previous explicit instantiation is here"
//@ diag: 19:22 error "duplicate explicit instantiation of 'n'"
//@ diag: 17:29 note "previous explicit instantiation is here"
template<class T> struct B {
  void h() {}
  static int n;
};
template<class T> int B<T>::n = 0;
extern template void B<int>::h();
template void B<int>::h();
template void B<int>::h();
extern template int B<int>::n;
template int B<int>::n;
template int B<int>::n;
