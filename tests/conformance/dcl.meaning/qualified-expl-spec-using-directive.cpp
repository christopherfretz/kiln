// [temp.expl.spec]/3: explicit class and variable template specializations
// named via a namespace qualifier are accepted when the template is found
// through a using-directive (clang 19; WP-3806).
//@ expect: compile-ok
//@ strict-diags

namespace M {
  template<class T> struct C;
  template<class T> extern int v;
}
namespace N {
  using namespace M;
}
template<> struct N::C<int> { static constexpr int k = 1; };
template<> int N::v<int> = 2;
static_assert(M::C<int>::k == 1);
