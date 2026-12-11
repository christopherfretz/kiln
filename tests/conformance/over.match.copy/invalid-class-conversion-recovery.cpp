// [over.match.copy]/1.2, [over.ics.list]/3, [dcl.init.list]/3.2: error
// recovery when a class a derivation test looks at is invalid (here not a
// template: a member of undeclared type). An invalid class is derived from
// nothing and nothing is derived from it, so neither conversion function
// is viable, nor is a list taken as its one element; the initialization
// reports clang's 'no viable conversion' or 'no matching function' with
// its candidates (WP-5056). Identical to clang 19 and 22.
//@ expect: compile-fail
//@ std: c++17
//@ strict-diags
//@ diag: 30:15 error "unknown type name 'Undeclared'"
//@ diag: 33:6 error "no viable conversion from 'Src' to 'Meta'"
//@ diag: 30:8 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'Src' to 'const Meta &' for 1st argument"
//@ diag: 30:8 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'Src' to 'Meta &&' for 1st argument"
//@ diag: 32:14 note "candidate function"
//@ diag: 35:17 error "no matching function for call to 'take'"
//@ diag: 34:6 note "candidate function not viable: no known conversion from 'Src' to 'Meta' for 1st argument"
//@ diag: 39:21 error "unknown type name 'Undeclared'"
//@ diag: 41:7 error "no viable conversion from 'Src2' to 'Meta2'"
//@ diag: 38:8 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'Src2' to 'const Meta2 &' for 1st argument"
//@ diag: 38:8 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'Src2' to 'Meta2 &&' for 1st argument"
//@ diag: 40:15 note "candidate function"
//@ diag: 47:12 error "no matching function for call to 'take2'"
//@ diag: 46:6 note "candidate function not viable: cannot convert initializer list argument to 'Meta2'"
//@ diag: 47:32 error "no viable conversion from 'D2' to 'int'"
//@ diag: 47:47 error "no viable conversion from 'D2' to 'int'"
//@ diag: 49:12 error "no matching function for call to 'take'"
//@ diag: 34:6 note "candidate function not viable: cannot convert initializer list argument to 'Meta'"
// (a) An invalid target class.
struct Meta { Undeclared x; int d; };
struct D : Meta {};
struct Src { operator D() const; };
Meta m = Src();
void take(Meta);
void f(Src s) { take(s); }

// (b) An invalid result class.
struct Meta2 { int d; };
struct D2 : Meta2 { Undeclared x; };
struct Src2 { operator D2() const; };
Meta2 m2 = Src2();

// The list-initialization paths: a single element of an invalid derived
// class, and an invalid target.
extern D2 y;
void take2(Meta2);
void g() { take2({y}); Meta2 a{y}; Meta2 b = {y}; }
extern D z;
void h() { take({z}); }
