// [expr.unary.op]/4, [over.over]/3: taking the address of a member function or
// member function template-id through an explicit object cannot form a pointer
// to a non-static member function, and requires a single specialization from
// the explicit arguments when taking `&s.f<args>`.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 34:29 error "cannot create a non-constant pointer to member function"
//@ diag: 35:35 error "cannot create a non-constant pointer to member function"
//@ diag: 36:35 error "cannot create a non-constant pointer to member function"
//@ diag: 37:26 error "cannot create a non-constant pointer to member function"
//@ diag: 38:26 error "cannot create a non-constant pointer to member function"
//@ diag: 39:35 error "cannot create a non-constant pointer to member function"
//@ diag: 40:8 error "variable 'm7' with type 'auto' has incompatible initializer of type '<overloaded function type>'"
struct S {
  static constexpr int sf_nt(int) { return 1; }
  static constexpr int sf_nt(int, long) { return 2; }

  constexpr int mf_nt(int) const { return 3; }
  constexpr int mf_nt(int, long) const { return 4; }

  template<class T> constexpr int mf(T) const { return 10; }
  template<class T, class U> constexpr int mf(T, U) const { return 20; }

  template<class T> constexpr int mix2(T) const { return 50; }
  template<class T, class U> static constexpr int mix2(T, U) { return 60; }

  template<class T, class U> static constexpr int sf2(T, U) { return 70; }
  template<class T, class U, class V> static constexpr int sf2(T, U, V) { return 80; }
};

void neg_tests() {
  S s{};
  S *sp = &s;
  int (S::*m1)(int) const = &s.mf<int>;
  int (S::*m2)(int, long) const = &sp->mf<int>;
  int (S::*m3)(int, long) const = &s.S::mf<int>;
  int (*m4)(int, long) = &s.sf2<int>;
  int (*m5)(int, long) = &s.S::sf_nt;
  int (S::*m6)(int, long) const = &s.S::mf_nt;
  auto m7 = &s.mix2<int>;
  (void)m1; (void)m2; (void)m3; (void)m4; (void)m5; (void)m6; (void)m7;
}
