// [class.copy.assign]/7, [over.match.oper]: with its member template
// `operator=` befriended by another class, a class whose copy assignment
// operator is implicitly deleted still cannot be assigned; the template is
// no substitute (WP-6009).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 18:30 error "object of type 'R' cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 12:76 note "copy assignment operator of 'R' is implicitly deleted because field 'r' is of reference type 'int &'"
//@ diag: 19:30 error "object of type 'C' cannot be assigned because its copy assignment operator is implicitly deleted"
//@ diag: 13:81 note "copy assignment operator of 'C' is implicitly deleted because field 'c' is of const-qualified type 'const int'"
struct R { template<class U> R& operator=(const U&) { return *this; } int& r; };
struct C { template<class U> C& operator=(const U&) { return *this; } const int c = 0; };
struct Z {
  template<class U> friend R& R::operator=(const U&);
  template<class U> friend C& C::operator=(const U&);
};
void f(R& a, const R& b) { a = b; }
void f(C& a, const C& b) { a = b; }
