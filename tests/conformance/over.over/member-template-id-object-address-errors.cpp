// [expr.unary.op]/4, [over.over]/1, /3: taking the address of a member
// function or member function template-id through an explicit object (including
// explicit `this->`) cannot form a pointer to a non-static member function,
// requires a single specialization from the explicit arguments when taking
// `&s.f<args>`, and diagnoses kept-overloaded `&s.mix2<int>` when used without
// a function-pointer target (`decltype`, `sizeof`, `(void)`, `== nullptr`).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 44:37 error "cannot create a non-constant pointer to member function"
//@ diag: 52:29 error "cannot create a non-constant pointer to member function"
//@ diag: 53:35 error "cannot create a non-constant pointer to member function"
//@ diag: 54:35 error "cannot create a non-constant pointer to member function"
//@ diag: 55:26 error "cannot create a non-constant pointer to member function"
//@ diag: 56:26 error "cannot create a non-constant pointer to member function"
//@ diag: 57:35 error "cannot create a non-constant pointer to member function"
//@ diag: 58:8 error "variable 'm7' with type 'auto' has incompatible initializer of type '<overloaded function type>'"
//@ diag: 59:22 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 37:35 note "possible target for call"
//@ diag: 38:51 note "possible target for call"
//@ diag: 60:38 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 37:35 note "possible target for call"
//@ diag: 38:51 note "possible target for call"
//@ diag: 61:12 error "reference to non-static member function must be called"
//@ diag: 62:14 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 37:35 note "possible target for call"
//@ diag: 38:51 note "possible target for call"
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

  void neg_this() const {
    int (S::*m0)(int, long) const = &this->S::mf<int>;
    (void)m0;
  }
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
  using D = decltype(&s.mix2<int>);
  constexpr unsigned long sz = sizeof(&s.mix2<int>);
  (void)&s.mix2<int>;
  bool eq = (&s.mix2<int> == nullptr);
  (void)m1; (void)m2; (void)m3; (void)m4; (void)m5; (void)m6; (void)m7;
  (void)sz; (void)eq;
}
