// [dcl.fct.default]/4: a friend declaration adds no default argument to a
// function found through a using-declaration, and is not the declaration
// the notes name: they point at the redeclaration that has it. clang 22 and
// 19 name the declaration the using-declaration named (WP-5941).
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang names the declaration the using-declaration named
//@ diag: 28:9 error "no matching function for call to 'two'"
//@ diag: 21:5 note "candidate function not viable: requires at least 1 argument, but 0 were provided"
//@ diag: 16:5 note "candidate function not viable: requires 3 arguments, but 0 were provided"
//@ diag: 29:16 error "too few arguments to function call, expected at least 1, have 0"
//@ diag: 20:5 note "'one' declared here"
// clang-format off
namespace p { int one(int, int);
int two(int, int);
int two(char *, char *, char *);
}
namespace q { using p::one; using p::two; }
namespace p {
int one(int, int = 5);
int two(int, int = 5);
class C {
  friend int one(int, int);
  friend int two(int, int);
};
}

int a = q::two();
int b = q::one();
