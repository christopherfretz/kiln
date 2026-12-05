// [dcl.meaning.general]/2, [namespace.memdef]/2: qualified out-of-line
// function and variable definitions, explicit function template specializations
// and non-template tag definitions do not find targets through using-directives
// (WP-3799, WP-3806, WP-4543).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:9 error "out-of-line definition of 'f' does not match any declaration in namespace 'N'"
//@ diag: 17:8 error "no member named 'x' in namespace 'N'"
//@ diag: 18:20 error "no function template matches function template specialization 'g'"
//@ diag: 19:11 error "no struct named 'S' in namespace 'N'"

namespace M1 { void f(int); extern int x; template<class T> void g(T); struct S; }
namespace M2 { void f(int); extern int x; template<class T> void g(T); }
namespace N { using namespace M1; using namespace M2; }

void N::f(int) {}
int N::x = 1;
template<> void N::g<int>(int) {}
struct N::S {};
