// The declaration-order contract (spec/ast.md §4.6, WP-3900): outside
// class bodies, written declarations are numbered in the order of their
// loci in the translation unit ([basic.scope.pdecl]), and the
// declaration-extent dump prints them in that order. A namespace alias,
// then a macro writing a using-directive ([namespace.udir]) and a class:
// `al` < the directive < `A`. A class an elaborated-type-specifier in a
// parameter declares, and the parameter, precede the function, whose
// locus is after its complete declarator; a directive at block scope
// follows the declarations before it.
//@ decl-extents: order-using-directive.extents
namespace legacy {
namespace inner {
struct I {};
} // namespace inner
namespace al = inner;
#define M(n)                                                                   \
  using namespace al;                                                          \
  struct n {};
M(A);
void f(struct Q *q);
} // namespace legacy

void g() {
  int before = 0;
  using namespace legacy;
  A after;
  (void)before;
  (void)after;
}
