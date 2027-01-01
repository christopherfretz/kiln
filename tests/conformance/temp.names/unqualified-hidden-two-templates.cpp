// [basic.lookup.elab] The member hides B before the type-only ambiguity check.
//@ expect: compile-fail
//@ skip(clang): clang reports an unknown template name in the local base-specifier
//@ strict-diags
//@ diag: 15:26 error "explicit specialization of non-template struct 'B'"
//@ diag: 15:26 error "template 'B' cannot be referenced with the 'struct' specifier"
//@ diag: 13:40 note "declared here"
//@ diag: 16:33 error "explicit specialization of non-template struct 'B'"
//@ diag: 16:33 error "template 'B' cannot be referenced with the 'struct' specifier"
//@ diag: 13:40 note "declared here"

namespace a { template<class T> struct B {}; }
namespace b { template<class T> struct B {}; }
using namespace a; using namespace b;
struct E { int B; struct B<int> x; };
struct G { int B; friend struct B<int>; };
