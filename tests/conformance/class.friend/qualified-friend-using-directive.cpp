// [dcl.meaning]/1, [namespace.memdef]: a qualified friend declaration naming a
// namespace searches only that namespace and its inline namespace set, never
// namespaces nominated by using-directives.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 28:45 error "friend declaration of 'peek' does not match any declaration in namespace 'N1'"
//@ diag: 33:64 error "friend declaration of 'peek' does not match any declaration in namespace 'N2'"
//@ diag: 38:26 error "friend declaration of 'plain' does not match any declaration in namespace 'N3'"
//@ diag: 43:45 error "friend declaration of 'plain' does not match any declaration in namespace 'N4'"
//@ diag: 50:26 error "friend declaration of 'plain' does not match any declaration in namespace 'N5'"
//@ diag: 55:48 error "friend declaration of 'C' does not match any declaration in namespace 'N6'"

namespace M {
template <class T> int peek(const T&);
int plain(int);
template <class T> struct C {};
struct D {
  void f();
};
} // namespace M
// A second namespace declaring `plain` suppresses clang's typo-correction fixit
// so clang 19/22 and kiln emit the same `friend declaration ... does not match`.
namespace M_alt { int plain(int); }

namespace N1 {
using namespace M;
class S { template <class T> friend int N1::peek(const T&); };
} // namespace N1

namespace N2 {
using namespace M;
template <class V> class S { template <class T> friend int N2::peek(const T&); };
} // namespace N2

namespace N3 {
using namespace M;
class S { friend int N3::plain(int); };
} // namespace N3

namespace N4 {
using namespace M;
template <class V> class S { friend int N4::plain(int); };
} // namespace N4

namespace N5 {
inline namespace I {
using namespace M;
}
class S { friend int N5::plain(int); };
} // namespace N5

namespace N6 {
using namespace M;
class S { template <class T> friend struct N6::C; };
} // namespace N6

// Controls: elaborated friend class and member of a class found via
// using-directive are valid qualified lookups.
namespace N7 {
using namespace M;
class S {
  friend struct N7::D;
  friend void N7::D::f();
};
} // namespace N7
