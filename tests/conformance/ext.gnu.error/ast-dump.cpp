// GNU `error` / `warning` stay on the declaration as clang's ErrorAttr,
// with the spelling and the message (WP-4308): a redeclaration inherits
// the previous declaration's (marked Inherited, its message winning over
// a different one the redeclaration writes, with clang's warning), and so
// does a member and a function template. kiln-only golden (skip below).
//@ expect: ast
//@ oracle: none
//@ skip(clang): the clang-ast normalizer does not map declaration attributes yet (checked by hand against clang 19 and 22 `-ast-dump`)
//@ ast-filter: ew
//@ diag: 18:16 warning "attribute 'error' is already applied with different arguments"
//@ diag: 19:16 note "previous attribute is here"
//@ strict-diags
namespace ew {
__attribute__((error("boom"))) int a();
[[gnu::warning("careful")]] int w();
int w();
int w() { return 1; }
__attribute__((error("first"))) int r();
__attribute__((error("second"))) int r();
struct S {
  __attribute__((warning("mem"))) int m();
};
template <class T> __attribute__((error("tmpl"))) T t(T);
}
