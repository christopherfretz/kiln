// A qualified lookup can find a candidate in each of two nominated
// namespaces. The errors exercise name lookup and overload resolution.
//@ expect: compile-fail
//@ written-refs: qualified-route-ambiguity.refs
//@ diag: 17:32 error "reference to 'value' is ambiguous"
// The compilers list the two value candidates in different orders.
// The written-reference rows check both candidate identities and paths.
//@ diag: 18:25 error "call to 'f' is ambiguous"
//@ diag: 11:33 note "candidate function"
//@ diag: 12:34 note "candidate function"
namespace left { int value; int f(int); }
namespace right { int value; int f(int); }
namespace both {
using namespace ::left;
using namespace ::right;
}
int value_use() { return both::value; }
int call_use() { return both::f(0); }
