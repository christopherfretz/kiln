// [basic.scope.scope]/4: an alias template that redefines a class or an
// enumeration is diagnosed once; a later elaborated-type-specifier finds the
// tag alone. In a block, the typedef-name that the error names is the first.
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 22:20 error "redefinition of 'S' as different kind of symbol"
//@ diag: 21:8 note "previous definition is here"
//@ diag: 26:20 error "redefinition of 'E' as different kind of symbol"
//@ diag: 25:6 note "previous definition is here"
//@ diag: 28:46 error "redefinition of 'U' as different kind of symbol"
//@ diag: 28:21 note "previous definition is here"
//@ diag: 35:28 error "type alias redefinition with different types ('int' vs 'G')"
//@ diag: 35:9 note "previous definition is here"
//@ diag: 36:10 error "type alias 'H' cannot be referenced with the 'struct' specifier"
//@ diag: 35:9 note "declared here"
//@ diag: 37:24 error "typedef redefinition with different types ('G' vs 'int')"
//@ diag: 37:15 note "previous definition is here"
//@ diag: 38:10 error "typedef 'I' cannot be referenced with the 'struct' specifier"
//@ diag: 37:15 note "declared here"
struct S {};
template <class T> using S = T;
struct S *p;
extern struct ::S *q;
enum E {};
template <class T> using E = T;
enum E *e;
namespace m { union U {}; template <class T> using U = T; }
union m::U *u;
namespace n { using namespace m; }
union n::U *v;

struct G {};
int f() {
  using H = G; typedef int H;
  struct H *p;
  typedef int I; using I = G;
  struct I *q;
  return 0;
}
