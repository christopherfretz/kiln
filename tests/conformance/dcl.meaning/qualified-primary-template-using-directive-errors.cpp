// WP-4598, [class.pre]/3. The class template's declared namespace owns its definition.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:31 error "out-of-line definition of 'Primary' does not match any declaration in namespace 'Via'"
//@ diag: 16:33 error "out-of-line definition of 'Other' does not match any declaration in namespace 'Via'"

namespace Owner {
  template<class T> struct Primary;
  template<class T> struct Other;
}
namespace Via { using namespace Owner; }
namespace Alias = Via;

template<class T> struct Via::Primary {};
template<class T> struct Alias::Other {};

template<class T> struct Owner::Primary { static constexpr int value = 1; };
template<class T> struct Owner::Other { static constexpr int value = 2; };
static_assert(Owner::Primary<int>::value == 1 && Owner::Other<int>::value == 2);
