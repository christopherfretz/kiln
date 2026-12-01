// The declaration-extent table (spec/ast.md §19.4, WP-3850): an
// extension of a non-inline namespace written `inline` is ill-formed
// ([namespace.def.general]/3; clang errors and recovers with the
// namespace non-inline), but the record still says the opening wrote
// it.
//@ expect: compile-fail
//@ strict-diags
//@ decl-extents: written-inline-mismatch.extents
//@ diag: 12:18 error "non-inline namespace cannot be reopened as inline"
//@ diag: 11:11 note "previous definition is here"
namespace r {}
inline namespace r {}
