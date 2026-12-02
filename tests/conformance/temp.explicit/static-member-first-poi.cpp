// [temp.point], WP-3974: an odr-use or constant evaluation can establish
// a static data member's first point of instantiation.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++23
//@ diag: 28:22 error "duplicate explicit instantiation of 'v'"
//@ diag: 23:20 note "previous explicit instantiation is here"
//@ diag: 29:22 error "duplicate explicit instantiation of 'z'"
//@ diag: 24:20 note "previous explicit instantiation is here"
//@ diag: 30:22 error "duplicate explicit instantiation of 'n'"
//@ diag: 25:20 note "previous explicit instantiation is here"
//@ diag: 31:28 error "duplicate explicit instantiation of 'c'"
//@ diag: 26:23 note "previous explicit instantiation is here"
//@ diag: 34:23 error "duplicate explicit instantiation of 'v'"
//@ diag: 33:23 note "previous explicit instantiation is here"
template<class T> struct A {
  inline static int v = 1;
  inline static int z;
  static int n;
  static constexpr int c = 4;
};
template<class T> int A<T>::n = 2;
int* pv = &A<int>::v;
int* pz = &A<int>::z;
int* pn = &A<int>::n;
static_assert(A<int>::c == 4);
template struct A<int>;
template int A<int>::v;
template int A<int>::z;
template int A<int>::n;
template const int A<int>::c;
static_assert(sizeof(A<char>::v) == sizeof(int));
template int A<char>::v;
template int A<char>::v;
