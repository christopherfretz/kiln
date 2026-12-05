// WP-2363, WP-4602, [temp.param]. A friend template with a default
// can coexist with other overloads and with friends of distinct
// specializations when they declare different function templates.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
template<class T> struct S { template<class U = int> friend int g(S, U) { return 1; } };
S<int> s;
template<class U> int g(S<int>, U, int);
struct A;
template<class U> int f(const A&, U*);
struct A { template<class U = int> friend int f(A, U) { return 2; } };
template<class T> struct P { template<class U = int> friend int p(P, U) { return 3; } };
P<int> p1;
P<long> p2;
int k = g(s, 0) + f(A(), 0) + p(p1, 0) + p(p2, 0);

namespace Own {
  struct X { template<class T = int> friend constexpr int scope(X) { return sizeof(T); } };
}
namespace Other {
  template<class T> constexpr int scope(Own::X) { return sizeof(T) + 1; }
}
static_assert(scope(Own::X{}) == sizeof(int));
static_assert(Other::scope<int>(Own::X{}) == sizeof(int) + 1);

namespace Inherited {
  struct X;
  template<class T = int> constexpr int f(X);
  struct X { template<class T> friend constexpr int f(X) { return sizeof(T); } };
  static_assert(f(X{}) == sizeof(int));
}
