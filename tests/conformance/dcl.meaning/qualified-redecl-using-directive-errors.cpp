// [dcl.meaning.general]/2, [namespace.memdef]/2: qualified out-of-line
// function definitions, variable definitions, and explicit function template
// specializations in a namespace do not find targets through using-directives
// (WP-3799, WP-3806).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:9 error "out-of-line definition of 'f' does not match any declaration in namespace 'N'"
//@ diag: 16:8 error "no member named 'x' in namespace 'N'"
//@ diag: 17:20 error "no function template matches function template specialization 'g'"

namespace M1 { void f(int); extern int x; template<class T> void g(T); }
namespace M2 { void f(int); extern int x; template<class T> void g(T); }
namespace N { using namespace M1; using namespace M2; }

void N::f(int) {}
int N::x = 1;
template<> void N::g<int>(int) {}
