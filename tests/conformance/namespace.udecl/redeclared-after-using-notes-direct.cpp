// Twin of redeclared-after-using-notes.cpp without a using-declaration:
// the same three answers, from clang 22 and 19 too (WP-5941).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 24:9 error "no matching function for call to 'two'"
//@ diag: 20:5 note "candidate function not viable: requires at least 1 argument, but 0 were provided"
//@ diag: 15:5 note "candidate function not viable: requires 3 arguments, but 0 were provided"
//@ diag: 25:16 error "too few arguments to function call, expected at least 1, have 0"
//@ diag: 19:5 note "'one' declared here"
//@ diag: 26:15 error "invalid operands to binary expression ('int[3]' and 'const char[2]')"
// clang-format off
namespace p {
int one(int, int);
int two(int, int);
int two(char *, char *, char *);
extern int x[];
}
namespace p {
int one(int, int = 5);
int two(int, int = 5);
extern int x[3];
}

int a = p::two();
int b = p::one();
int *c = p::x + "x";
