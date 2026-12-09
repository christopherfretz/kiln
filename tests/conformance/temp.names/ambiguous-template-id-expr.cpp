// [basic.lookup.general]/1, [namespace.udir]/6, [temp.names]/1: an ambiguous
// function-template-id (colliding with a non-function via using-directives or
// an inline namespace) or concept-id in expression position is diagnosed once
// per site in kiln (clang emits the concept-id group twice per site).
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 25:22 error "reference to 'f' is ambiguous"
//@ diag: 21:38 note "candidate found by name lookup is 'N1::f'"
//@ diag: 22:20 note "candidate found by name lookup is 'N2::f'"
//@ diag: 31:25 error "reference to 'g' is ambiguous"
//@ diag: 28:25 note "candidate found by name lookup is 'W::g'"
//@ diag: 29:28 note "candidate found by name lookup is 'W::I::g'"
//@ diag: 37:23 error "reference to 'C' is ambiguous" dup(clang)
//@ diag: 33:42 note "candidate found by name lookup is 'C1::C'"
//@ diag: 34:42 note "candidate found by name lookup is 'C2::C'"
//@ diag: 43:27 error "reference to 'K' is ambiguous" dup(clang)
//@ diag: 40:29 note "candidate found by name lookup is 'WC::K'"
//@ diag: 41:50 note "candidate found by name lookup is 'WC::I::K'"

namespace N1 { template<class T> int f(T) { return 1; } }
namespace N2 { int f = 1; }
using namespace N1;
using namespace N2;
int use_f() { return f<int>(1); }

namespace W {
  template<class T> int g(T) { return 1; }
  inline namespace I { int g = 2; }
}
int use_g() { return W::g<int>(1); }

namespace C1 { template<class T> concept C = true; }
namespace C2 { template<class T> concept C = false; }
using namespace C1;
using namespace C2;
bool use_c() { return C<int>; }

namespace WC {
  template<class T> concept K = true;
  inline namespace I { template<class T> concept K = false; }
}
bool use_k() { return WC::K<int>; }
