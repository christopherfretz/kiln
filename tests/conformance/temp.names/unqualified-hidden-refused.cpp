// [basic.lookup.elab], [class.derived.general] A member or local hides B.
//@ expect: compile-fail
//@ skip(clang): clang reports an unknown template name in the local base-specifier
//@ strict-diags
//@ diag: 15:26 error "explicit specialization of non-template struct 'B'"
//@ diag: 15:26 error "template 'B' cannot be referenced with the 'struct' specifier"
//@ diag: 13:40 note "declared here"
//@ diag: 16:33 error "explicit specialization of non-template struct 'B'"
//@ diag: 16:33 error "template 'B' cannot be referenced with the 'struct' specifier"
//@ diag: 13:40 note "declared here"
//@ diag: 17:34 error "expected class name"

namespace n { template<class T> struct B {}; }
using namespace n;
struct E { int B; struct B<int> x; };
struct G { int B; friend struct B<int>; };
void f() { int B = 0; struct D : B<int> {}; }
