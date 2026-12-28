// The declaration a mistaken definition through the enclosing namespace of
// an inline one is compared with is the newest, also where a
// using-declaration names an older one: the note of clang 22 and 19
// (WP-5941).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:9 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 12:26 note "previous declaration is here"
// clang-format off
namespace q { inline namespace v { int f(int, int); }
using v::f;
inline namespace v { int f(int, int = 5); }
}
char q::f(int, int b) { return b; }
