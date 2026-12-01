// The declaration-extent table (spec/ast.md §19.4, WP-3850): each
// namespace opening's header, from its `inline` or `namespace` to its
// `{`: the `namespace` keyword (` ns=`), each component's `inline` (the
// nested `a::inline b::c` gives a, b and c one header, b's `inline`
// after `::`), whether it holds an attribute (` header-attrs`, also one
// sema drops as unknown) and whether a header token is not spelled in
// the file (` header-unspelled`: a name from a macro, a macro that
// expands to nothing); comments between header tokens are spelled text.
//@ decl-extents: namespace-header.extents
//@ std: c++20
//@ diag: 15:13 warning "unknown attribute 'foo' ignored"
#define NS n
#define EMPTY
namespace a::inline b::c {}
namespace [[foo]] u {}
namespace [[deprecated]] d {}
namespace NS {}
inline EMPTY namespace e {}
namespace /* a comment */ f // and another
{}
namespace g __attribute__((visibility("default"))) {}
