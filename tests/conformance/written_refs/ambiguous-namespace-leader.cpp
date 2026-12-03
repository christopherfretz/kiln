//@ expect: compile-fail
//@ written-refs: ambiguous-namespace-leader.refs
//@ diag: 8:20 error "reference to 'n' is ambiguous"
namespace x { namespace n { int f(); } }
namespace y { namespace n { int f(); } }
using namespace x;
using namespace y;
int use() { return n::f(); }
