//@ expect: ir
//@ std: c++20
//@ xfail(kiln): WP-6832, the template loads _ZN1a1xE instead of _ZN1a1i1xE
namespace a {
inline namespace i {
void f() { extern int x; }
int x = 1;
}
}
namespace a {
template<class T> int k(T) { extern int x; return x; }
template int k(int);
}
