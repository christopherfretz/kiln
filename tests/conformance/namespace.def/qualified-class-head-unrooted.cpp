// [namespace.memdef] and [class.pre], WP-4393.
//@ std: c++20
//@ expect: compile-ok
namespace N { struct S; }
struct N::S {};
static_assert(sizeof(N::S) > 0);
