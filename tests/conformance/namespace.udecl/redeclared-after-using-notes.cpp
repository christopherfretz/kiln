// [namespace.udecl]/9 note 4: a diagnostic about an entity found through
// an older using-declaration reads the entity as it is at that point (its
// default arguments, its completed array type) and names the declaration
// that says so. clang 22 and 19 word all three from the declaration the
// using-declaration named; without one they answer as kiln does here:
// redeclared-after-using-notes-direct.cpp (WP-5941).
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang words the diagnostics from the declaration the using-declaration named
//@ diag: 30:9 error "no matching function for call to 'two'"
//@ diag: 26:5 note "candidate function not viable: requires at least 1 argument, but 0 were provided"
//@ diag: 20:5 note "candidate function not viable: requires 3 arguments, but 0 were provided"
//@ diag: 31:16 error "too few arguments to function call, expected at least 1, have 0"
//@ diag: 25:5 note "'one' declared here"
//@ diag: 32:15 error "invalid operands to binary expression ('int[3]' and 'const char[2]')"
// clang-format off
namespace p {
int one(int, int);
int two(int, int);
int two(char *, char *, char *);
extern int x[];
}
namespace q { using p::one; using p::two; using p::x; }
namespace p {
int one(int, int = 5);
int two(int, int = 5);
extern int x[3];
}

int a = q::two();
int b = q::one();
int *c = q::x + "x";
