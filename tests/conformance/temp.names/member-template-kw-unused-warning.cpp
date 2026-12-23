// [temp.names]/5: naming an internal-linkage static data member only in a
// failed `p->template sv<int>(1)` SFINAE probe does not mark it used, matching
// clang 19 and 22 under `-Wunused-variable` (WP-5530).
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wunused-variable
//@ strict-diags
//@ diag: 12:67 warning "unused variable 'sv' [-Wunused-variable]"

template<class T> auto f(T* p, int) -> decltype(p->template m<int>(1)) { return 0; }
template<class T> long f(T*, long) { return 0; }
namespace { struct S { int m(int); static int sm(int); static int sv; void other(); }; }
template<class T> auto g(T* p, int) -> decltype(p->template sm<int>(1)) { return 0; }
template<class T> long g(T*, long) { return 0; }
template<class T> auto h(T* p, int) -> decltype(p->template sv<int>(1)) { return 0; }
template<class T> long h(T*, long) { return 0; }
long use() { S* s = nullptr; return f(s, 0) + g(s, 0) + h(s, 0); }
