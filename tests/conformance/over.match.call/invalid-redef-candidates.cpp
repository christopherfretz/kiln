// [over.match], [basic.def.odr] (WP-3958): an invalid redefinition of an
// already-valid function stays in overload sets (free calls, member calls,
// operators, address-of-overload) and appears in candidate notes; an
// invalid return-type-only redeclaration is excluded so it neither
// duplicates candidate notes nor causes spurious ambiguity.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 41:6 error "redefinition of 'f'"
//@ diag: 40:6 note "previous definition is here"
//@ diag: 43:13 error "no matching function for call to 'f'"
//@ diag: 41:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'int' for 1st argument"
//@ diag: 42:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'double' for 1st argument"
//@ diag: 47:6 error "redefinition of 'amb'"
//@ diag: 46:6 note "previous definition is here"
//@ diag: 49:13 error "call to 'amb' is ambiguous"
//@ diag: 47:6 note "candidate function"
//@ diag: 48:6 note "candidate function"
//@ diag: 52:5 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 51:6 note "previous definition is here"
//@ diag: 54:13 error "no matching function for call to 'r'"
//@ diag: 51:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'int' for 1st argument"
//@ diag: 53:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'double' for 1st argument"
//@ diag: 57:6 error "redefinition of 'del'"
//@ diag: 56:6 note "previous definition is here"
//@ diag: 59:13 error "no matching function for call to 'del'"
//@ diag: 57:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'int' for 1st argument"
//@ diag: 58:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'double' for 1st argument"
//@ diag: 63:9 error "redefinition of 'mf'"
//@ diag: 62:9 note "previous definition is here"
//@ diag: 64:18 error "no matching member function for call to 'mf'"
//@ diag: 61:31 note "candidate function not viable: no known conversion from 'const char[3]' to 'double' for 1st argument"
//@ diag: 63:9 note "candidate function not viable: no known conversion from 'const char[3]' to 'int' for 1st argument"
//@ diag: 68:6 error "redefinition of 'operator+'"
//@ diag: 67:6 note "previous definition is here"
//@ diag: 70:20 error "invalid operands to binary expression ('Tag' and 'const char[3]')"
//@ diag: 68:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'int' for 2nd argument"
//@ diag: 69:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'double' for 2nd argument"

void f(int) {}
void f(int) {}
void f(double);
void g1() { f("hi"); f(1); }
void (*fp)(int) = &f;

void amb(int) {}
void amb(int) {}
void amb(long);
void g2() { amb(1.5); }

void r(int) {}
int r(int);
void r(double);
void g3() { r("hi"); r(1); }

void del(int) = delete;
void del(int) = delete;
void del(double);
void g4() { del("hi"); }

struct S { void mf(int); void mf(double); };
void S::mf(int) {}
void S::mf(int) {}
void g5(S s) { s.mf("hi"); }

struct Tag {};
void operator+(Tag, int) {}
void operator+(Tag, int) {}
void operator+(Tag, double);
void g6(Tag t) { t + "hi"; }
