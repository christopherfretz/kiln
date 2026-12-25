// [class.copy.ctor]/10, [class.copy.assign]/7: what a copy of a class with an
// anonymous struct says whose member cannot be copied (WP-6566). clang 19 says
// less: it stops at the anonymous struct. For the `const` and the reference
// member at level 19: anonymous-struct-copy-use-level-19.cpp.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang>=22
//@ diag: 33:10 error "call to implicitly-deleted copy constructor of 'Member'"
//@ diag: 28:17 note "copy constructor of 'Member' is implicitly deleted because field"
//@ diag: 28:33 note "is implicitly deleted because field 'n' has a deleted copy constructor"
//@ diag: 27:37 note "'NoCopy' has been explicitly marked deleted here"
//@ diag: 34:5 error "object of type 'Member' cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 28:17 note "copy assignment operator of 'Member' is implicitly deleted because field"
//@ diag: 28:33 note "is implicitly deleted because field 'n' has a deleted copy assignment operator"
//@ diag: 27:78 note "'operator=' has been explicitly marked deleted here"
//@ diag: 35:5 error "object of type 'Const' cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 29:16 note "copy assignment operator of 'Const' is implicitly deleted because field"
//@ diag: 29:35 note "is implicitly deleted because field 'c' is of const-qualified type 'const int'"
//@ diag: 36:5 error "object of type 'Reference' cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 30:20 note "copy assignment operator of 'Reference' is implicitly deleted because field"
//@ diag: 30:34 note "is implicitly deleted because field 'r' is of reference type 'int &'"
//@ diag: 37:10 error "call to implicitly-deleted copy constructor of 'Nested'"
//@ diag: 31:17 note "copy constructor of 'Nested' is implicitly deleted because field"
//@ diag: 31:26 note "is implicitly deleted because field"
//@ diag: 31:42 note "is implicitly deleted because field 'n' has a deleted copy constructor"
//@ diag: 27:37 note "'NoCopy' has been explicitly marked deleted here"
struct NoCopy { NoCopy() = default; NoCopy(const NoCopy &) = delete; NoCopy &operator=(const NoCopy &) = delete; int i; };
struct Member { struct { NoCopy n; }; };
struct Const { struct { const int c = 1; }; };
struct Reference { struct { int &r; }; };
struct Nested { struct { struct { NoCopy n; }; int k; }; };
void f(Member &m, Const &c, Reference &r, Nested &n) {
  Member m2 = m;
  m = m2;
  c = c;
  r = r;
  Nested n2(n);
}
