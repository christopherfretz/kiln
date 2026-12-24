// [dcl.link]/6: outside a template, a block-scope declaration at global scope
// declares the global namespace's own variable ([dcl.meaning.general]/3.5), not
// the extern "C" one of an inline namespace that a block there declared first,
// and conflicts with it. GCC 14 and 16.1 accept this. In another namespace than
// the global one the two variables do not conflict. WP-6270.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:23 error "declaration of 'h1' in global scope conflicts with declaration with C language linkage"
//@ diag: 12:56 note "declared with C language linkage here"
//@ diag: 15:23 error "declaration of 'h2' in global scope conflicts with declaration with C language linkage"
//@ diag: 13:56 note "declared with C language linkage here"
inline namespace q { extern "C" void f1() { extern int h1; } extern "C" int h1; }
inline namespace q { extern "C" void f2() { extern int h2; } extern int h2; }
int g1() { extern int h1; return h1; }
int g2() { extern int h2; return h2; }
namespace a { inline namespace i { extern "C" void f3() { extern int h3; } extern "C" int h3; } }
namespace a { int g3() { extern int h3; return h3; } }
