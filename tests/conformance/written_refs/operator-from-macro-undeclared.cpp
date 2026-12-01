// An unqualified operator-function-id whose `operator` a macro spells
// and whose `==` is written in the file, naming nothing (a member
// `operator==` is not found by unqualified lookup): it is recorded
// unresolved, with one range in one space (spec/ast.md §18.2.1,
// WP-3866).
//@ std: c++26
//@ expect: compile-fail
//@ written-refs: operator-from-macro-undeclared.refs
//@ diag: 12:10 error "use of undeclared 'operator=='"
#define OP operator
struct R { bool operator==(const R&) const = default; };
bool d = OP==(R{}, R{});
