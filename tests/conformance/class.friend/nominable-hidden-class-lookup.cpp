// A qualified definition can redeclare the hidden friend after these lookups.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:4 error "no type named 'S' in namespace 'N'"
//@ diag: 14:11 error "no struct named 'S' in namespace 'N'"
//@ diag: 15:35 error "no struct named 'S' in namespace 'N'"
//@ diag: 17:11 error "no struct named 'S' in namespace 'D'"
//@ diag: 18:24 error "no member named 'S' in namespace 'N'"
//@ diag: 19:11 error "no struct named 'S' in namespace 'U'"

namespace N { struct Holder { friend struct S; }; }
N::S *ordinary;
struct N::S *elaborated;
struct Another { friend struct N::S; };
namespace D { using namespace N; }
struct D::S {};
namespace U { using N::S; }
struct U::S {};
struct N::S {};
N::S visible;
