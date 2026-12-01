// [namespace.def.general]/1: a nested-namespace-definition has no
// attribute-specifier-seq, so any attribute-specifier before its name is
// ill-formed, an empty `[[]]` (as a macro can expand to) included; and only
// an inner namespace of one may be `inline` (`namespace a::inline b`), so a
// leading `inline` is ill-formed. clang: "attributes cannot be specified on a
// nested namespace definition" at the first specifier and "nested namespace
// definition cannot be 'inline'" at `inline`, in that order; the outermost
// namespace is still opened (inline). Reported by a tooling client
// (WP-3856).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 19:11 error "attributes cannot be specified on a nested namespace definition"
//@ diag: 20:11 error "attributes cannot be specified on a nested namespace definition"
//@ diag: 21:11 error "attributes cannot be specified on a nested namespace definition"
//@ diag: 24:1 error "nested namespace definition cannot be 'inline'"
//@ diag: 25:1 error "nested namespace definition cannot be 'inline'"
//@ diag: 27:18 error "attributes cannot be specified on a nested namespace definition"
//@ diag: 27:1 error "nested namespace definition cannot be 'inline'"
namespace [[deprecated]] acme::v2 {}
namespace [[]] acme::v3 {}
namespace [[]] [[deprecated]] acme::v4 {}
namespace [[]] acme {}
namespace [[deprecated]] acme2 {}
inline namespace acme3::v2 {}
inline namespace acme4::inline v3 {}
namespace acme5::inline v4 {}
inline namespace [[]] acme6::v2 {}
