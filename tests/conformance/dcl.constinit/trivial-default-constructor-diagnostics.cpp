// Objects of a trivial default constructor (WP-5584): the variable is not
// evaluated for its verdict at the declaration, but `constexpr`, `const`
// and `constinit` still report that nothing initializes it.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 33:13 error "default initialization of an object of const type 'const P' without a user-provided default constructor"
//@ diag: 34:9 error "default initialization of an object of const type 'const P' without a user-provided default constructor"
//@ diag: 35:13 error "variable does not have a constant initializer"
//@ diag: 35:1 note "required by 'constinit' specifier here"
//@ diag: 35:13 note "subobject 'a' is not initialized"
//@ diag: 30:7 note "subobject declared here"
//@ diag: 36:13 error "variable does not have a constant initializer"
//@ diag: 36:1 note "required by 'constinit' specifier here"
//@ diag: 36:13 note "subobject 'a' is not initialized"
//@ diag: 30:7 note "subobject declared here"
//@ diag: 37:26 error "variable does not have a constant initializer"
//@ diag: 37:1 note "required by 'constinit' specifier here"
//@ diag: 37:26 note "subobject 'a' is not initialized"
//@ diag: 30:7 note "subobject declared here"
//@ diag: 38:31 error "variable does not have a constant initializer"
//@ diag: 38:19 note "required by 'constinit' specifier here"
//@ diag: 38:31 note "subobject 'a' is not initialized"
//@ diag: 30:7 note "subobject declared here"
//@ diag: 44:15 error "constexpr variable 'r1' must be initialized by a constant expression"
//@ diag: 42:41 note "read of non-constexpr variable 'plain' is not allowed in a constant expression"
//@ diag: 44:20 note "in call to 'read(plain)'"
//@ diag: 43:3 note "declared here"
struct P {
  int a;
};
struct Empty {};
constexpr P p1;
const P p2;
constinit P p3;
constinit P p4[2];
constinit thread_local P p5;
void f() { static constinit P p6; }
constexpr Empty e1;
const Empty e2;
constinit Empty e3;
constexpr int read(const P &p) { return p.a; }
P plain;
constexpr int r1 = read(plain);
constexpr P ok1{};
const P ok2 = P();
static_assert(read(ok1) == 0);
