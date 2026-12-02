// [over.match], [basic.def.odr] (WP-3958): an invalid redefinition of an
// already-valid function stays in overload sets (free calls, member calls,
// operators, address-of-overload) and appears in candidate notes; an
// invalid return-type-only redeclaration is excluded so it neither
// duplicates candidate notes nor causes spurious ambiguity; calling a
// deleted function after an invalid non-deleted redefinition still reports
// call to deleted function.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 59:6 error "redefinition of 'f'"
//@ diag: 58:6 note "previous definition is here"
//@ diag: 61:13 error "no matching function for call to 'f'"
//@ diag: 59:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'int' for 1st argument"
//@ diag: 60:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'double' for 1st argument"
//@ diag: 65:6 error "redefinition of 'amb'"
//@ diag: 64:6 note "previous definition is here"
//@ diag: 67:13 error "call to 'amb' is ambiguous"
//@ diag: 65:6 note "candidate function"
//@ diag: 66:6 note "candidate function"
//@ diag: 70:5 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 69:6 note "previous definition is here"
//@ diag: 72:13 error "no matching function for call to 'r'"
//@ diag: 69:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'int' for 1st argument"
//@ diag: 71:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'double' for 1st argument"
//@ diag: 75:6 error "redefinition of 'del'"
//@ diag: 74:6 note "previous definition is here"
//@ diag: 77:13 error "no matching function for call to 'del'"
//@ diag: 75:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'int' for 1st argument"
//@ diag: 76:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'double' for 1st argument"
//@ diag: 81:9 error "redefinition of 'mf'"
//@ diag: 80:9 note "previous definition is here"
//@ diag: 82:18 error "no matching member function for call to 'mf'"
//@ diag: 79:31 note "candidate function not viable: no known conversion from 'const char[3]' to 'double' for 1st argument"
//@ diag: 81:9 note "candidate function not viable: no known conversion from 'const char[3]' to 'int' for 1st argument"
//@ diag: 86:6 error "redefinition of 'operator+'"
//@ diag: 85:6 note "previous definition is here"
//@ diag: 88:20 error "invalid operands to binary expression ('Tag' and 'const char[3]')"
//@ diag: 86:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'int' for 2nd argument"
//@ diag: 87:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'double' for 2nd argument"
//@ diag: 91:6 error "redefinition of 'd1'"
//@ diag: 90:6 note "previous definition is here"
//@ diag: 92:13 error "call to deleted function 'd1'"
//@ diag: 91:6 note "candidate function has been implicitly deleted"
//@ diag: 95:6 error "redefinition of 'd2'"
//@ diag: 94:6 note "previous definition is here"
//@ diag: 97:13 error "no matching function for call to 'd2'"
//@ diag: 95:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'int' for 1st argument"
//@ diag: 96:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'double' for 1st argument"
//@ diag: 97:23 error "call to deleted function 'd2'"
//@ diag: 95:6 note "candidate function has been implicitly deleted"
//@ diag: 96:6 note "candidate function"
//@ diag: 100:6 error "redefinition of 'sf'"
//@ diag: 99:6 note "previous definition is here"
//@ diag: 101:13 error "no matching function for call to 'sf'"
//@ diag: 100:6 note "candidate function not viable: no known conversion from 'const char[3]' to 'int' for 1st argument"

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

void d1(int) = delete;
void d1(int) {}
void g7() { d1(1); }

void d2(int) = delete;
void d2(int) {}
void d2(double);
void g8() { d2("hi"); d2(1); }

void sf(int) {}
void sf(int) {}
void g9() { sf("hi"); sf(1); }
