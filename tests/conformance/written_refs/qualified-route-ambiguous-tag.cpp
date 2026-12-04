// Recovery after ambiguous qualified tag lookup preserves its candidates.
// A failed qualified lookup has a complete empty candidate set.
//@ expect: compile-fail
//@ written-refs: qualified-route-ambiguous-tag.refs
//@ diag: 14:5 error "reference to 'T' is ambiguous"
//@ diag: 15:11 error "no member named 'missing' in namespace 'l2'"
//@ diag: 16:37 error "no member named 'absent' in namespace 'l2'"
namespace l1 { struct T {}; }
namespace r1 { struct T {}; }
namespace l2 {
using namespace l1;
using namespace r1;
}
l2::T bad;
using l2::missing;
int missing_function() { return l2::absent(); }
