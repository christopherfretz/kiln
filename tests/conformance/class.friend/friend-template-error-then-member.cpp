// [class.friend]/1: a rejected friend template declaration does not affect
// the declaration after it: the member function template, the member and the
// implicit assignment operators of the class are found (WP-6009).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 13:35 error "friend declaration of 'g' does not match any declaration in 'M'"
//@ diag: 18:32 error "redefinition of 'fr'"
//@ diag: 17:32 note "previous definition is here"
//@ diag: 22:43 error "friend declaration of 'operator=' does not match any declaration in 'M'"
struct M { int f(int); template<class U> M& operator=(const U&) { return *this; } int k; };
struct Z1 {
  template<class U> friend int M::g(U);
  int get() { return 1; }
};
struct Z2 {
  template<class U> friend int fr(U) { return 1; }
  template<class U> friend int fr(U) { return 2; }
  template<class U> int get(U) { return 1; }
};
struct Z3 {
  template<class U, class V> friend M& M::operator=(const U&);
  int k;
};
static_assert(__is_trivially_assignable(M&, const M&) && __is_trivially_assignable(Z3&, const Z3&));
int use() { Z1 a; Z2 b; Z3 c{1}, d{2}; c = d; return a.get() + b.get(1) + c.k; }
