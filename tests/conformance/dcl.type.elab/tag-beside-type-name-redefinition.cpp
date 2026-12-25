// [basic.scope.scope]/4: an alias template that redefines a class or an
// enumeration is diagnosed once; a later elaborated-type-specifier finds the
// tag alone.
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:20 error "redefinition of 'S' as different kind of symbol"
//@ diag: 13:8 note "previous definition is here"
//@ diag: 18:20 error "redefinition of 'E' as different kind of symbol"
//@ diag: 17:6 note "previous definition is here"
//@ diag: 20:46 error "redefinition of 'U' as different kind of symbol"
//@ diag: 20:21 note "previous definition is here"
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
