// [class.pre]/3 requires the corresponding declarations to have one target scope.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): Clang silently discards the ambiguous definition
//@ diag: 17:11 error "reference to 'S' is ambiguous"
//@ diag: 14:8 note "candidate found by name lookup is 'N::S'"
//@ diag: 15:52 note "candidate found by name lookup is 'N::I::S'"
//@ diag: 23:19 error "reference to 'S' is ambiguous"
//@ diag: 20:52 note "candidate found by name lookup is 'Ambiguous::I::S'"
//@ diag: 21:52 note "candidate found by name lookup is 'Ambiguous::J::S'"

namespace N {
struct S;
inline namespace I { struct Holder { friend struct S; }; }
}
struct N::S {};

namespace Ambiguous {
inline namespace I { struct Holder { friend struct S; }; }
inline namespace J { struct Holder { friend struct S; }; }
}
struct Ambiguous::S {};
