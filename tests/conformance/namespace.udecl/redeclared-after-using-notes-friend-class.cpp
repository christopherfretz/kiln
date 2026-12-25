// The lookup that a friend declaration's qualifier directs into a namespace
// finds a variable through a using-declaration: the note names the
// redeclaration made after it, as for a direct lookup ([namespace.udecl]/9,
// WP-5941). clang 22 and 19 name the declaration the using-declaration
// named.
//@ expect: compile-fail
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ skip(clang): clang names the declaration the using-declaration named
//@ strict-diags
//@ diag: 22:19 error "redefinition of 'k' as different kind of symbol"
//@ diag: 19:26 note "previous definition is here"
namespace p {
extern int k;
}
namespace q {
using p::k;
}
namespace p { extern int k; }
struct S {
  template <class T>
  friend class q::k;
};
