// [dcl.meaning.general]/2, [basic.link]/8: the block-scope declarations a
// friend qualified by a namespace finds are those of the namespace and its
// inline namespaces, no others, and only where no friend of the namespace
// declared the function. WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 11:26 error "friend declaration of 'h' does not match any declaration in namespace 'a'"
//@ diag: 13:26 error "friend declaration of 'h' does not match any declaration in namespace 'c'"
namespace a { namespace b { void f() { long h(int); } } }
struct S { friend int a::h(int); };
namespace c { namespace b { inline namespace i { void f() { int h(int); } } } }
struct T { friend int c::h(int); friend int c::b::h(int); };
namespace e { inline namespace i { inline namespace j { void f() { int h(int); } } } }
struct U { friend int e::h(int); };
