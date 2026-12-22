// [temp.names]/5: `template` after `.` or `->` cannot precede `::` (a
// global-scope nested-name-specifier). Reduced from real code (WP-5530).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 10:52 error "expected unqualified-id"

namespace old { template<class> struct X { static int k() { return 1; } }; struct Y {}; }
namespace neu {
template<class T> int f(T* p) { return p->template ::old::X<typename T::Arg>::k(); }
}
struct S : old::X<old::Y> {
  using Arg = old::Y;
  template<class> struct X { static int k() { return 2; } };
};
int use(S* s) { return neu::f(s); }
