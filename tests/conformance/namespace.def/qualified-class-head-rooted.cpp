// [namespace.memdef] and [class.pre], WP-4393.
//@ std: c++20
//@ expect: compile-ok
//@ xfail(gcc): GCC 16.1 rejects global qualification in the class-head
namespace N { struct S; }
struct ::N::S {};
static_assert(sizeof(N::S) > 0);
