// The declaration-extent table (spec/ast.md §19.4, WP-3850): every
// namespace opening records the `inline` written on it (` inline=` in
// the dump), not the namespace's inlineness: an extension of an inline
// namespace may omit the keyword ([namespace.def.general]/3), so the
// second opening of `a` writes none although `a` stays inline. The
// inline component of a nested definition, an unnamed inline namespace,
// an `inline` from a macro (spelled in the #define, ` inline-exp=` its
// use), an attribute after `namespace`, and a _Pragma between the two
// keywords.
//@ decl-extents: written-inline.extents
//@ std: c++20
//@ diag: 18:11 warning "inline namespace reopened as a non-inline namespace"
//@ diag: 15:18 note "previous definition is here"
#define INL inline
inline namespace a {
int ax;
}
namespace a {
int ay;
}
namespace x::inline y {}
inline namespace {
int hidden;
}
INL namespace m {}
inline namespace [[deprecated]] d {}
inline _Pragma("GCC diagnostic push") namespace p {}
_Pragma("GCC diagnostic pop")
int use = a::ax + ay + hidden;
