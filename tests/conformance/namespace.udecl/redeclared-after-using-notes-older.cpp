// Two notes that a redeclaration after the using-declaration makes worse,
// pinned with today's wording; WP-6024 changes them. The note for a deleted
// function names a later declaration, which is not the deleted one, and says
// "implicitly" (or "explicitly marked deleted here"); the note for an
// argument loses the parameter's name when the redeclaration leaves it out.
// clang 22 and 19 say the same without a using-declaration, and through one
// name the declaration the using-declaration named (WP-5941).
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang words the notes from the declaration the using-declaration named
//@ diag: 32:9 error "call to deleted function 'gone'"
//@ diag: 27:5 note "candidate function has been implicitly deleted"
//@ diag: 21:5 note "candidate function not viable: no known conversion from 'int' to 'char *' for 1st argument"
//@ diag: 33:12 error "attempt to use a deleted function"
//@ diag: 28:5 note "'only' has been explicitly marked deleted here"
//@ diag: 34:18 error "cannot initialize a parameter of type 'int' with an lvalue of type 'const char[2]'"
//@ diag: 29:14 note "passing argument to parameter here"
// clang-format off
namespace p {
int gone(int) = delete;
int gone(char *);
int only(int) = delete;
int named(int count);
}
namespace q { using p::gone; using p::only; using p::named; }
namespace p {
int gone(int);
int only(int);
int named(int);
}

int a = q::gone(1);
int b = q::only(1);
int c = q::named("x");
