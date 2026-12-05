// WP-4571: qualified class definitions must identify a target ([class.pre]/3).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 13:11 error "no struct named 'Q' in namespace 'X'"
//@ diag: 18:11 error "no struct named 'Q' in namespace 'Y'"
//@ diag: 23:11 error "no struct named 'Q' in namespace 'Z'"
//@ diag: 26:18 error "redefinition of 'Q' as different kind of symbol"
//@ diag: 25:47 note "previous definition is here"
//@ diag: 29:21 error "unknown type name 'UnknownType'"

namespace X {}
struct X::Q { UnknownType missing; };
namespace X { struct Q { int member; }; }
static_assert(requires(X::Q q) { q.member; });

namespace Y { int Q; }
struct Y::Q { UnknownType non_tag; };

namespace A { struct Q; }
namespace B { struct Q; }
namespace Z { using namespace A; using namespace B; }
struct Z::Q { UnknownType nominated; };

namespace Template { template<class T> struct Q; }
struct Template::Q { UnknownType wrong_kind; };

namespace Control { inline namespace I { struct Q; } }
struct Control::Q { UnknownType member; };
