// [expr.unary.op]/4, [over.over]/1, /3, [expr.unary.noexcept], [expr.typeid],
// [expr.ref]/7.3.2, [expr.cast]: taking the address of a member function or
// member function template-id through an explicit object (including explicit
// `this->`) cannot form a pointer to a non-static member function, requires a
// single specialization from the explicit arguments when taking `&s.f<args>`,
// diagnoses kept-overloaded `&s.mix2<int>` in targetless contexts (`decltype`,
// `sizeof`, `noexcept`, `typeid`, `__is_lvalue_expr`, `__is_rvalue_expr`,
// `== nullptr`), and diagnoses `(void)` casts of a mixed zero-arg non-static
// template-id without the zero-argument call hint.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 77:37 error "cannot create a non-constant pointer to member function"
//@ diag: 85:29 error "cannot create a non-constant pointer to member function"
//@ diag: 86:35 error "cannot create a non-constant pointer to member function"
//@ diag: 87:35 error "cannot create a non-constant pointer to member function"
//@ diag: 88:26 error "cannot create a non-constant pointer to member function"
//@ diag: 89:26 error "cannot create a non-constant pointer to member function"
//@ diag: 90:35 error "cannot create a non-constant pointer to member function"
//@ diag: 91:8 error "variable 'm7' with type 'auto' has incompatible initializer of type '<overloaded function type>'"
//@ diag: 92:22 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 67:35 note "possible target for call"
//@ diag: 68:51 note "possible target for call"
//@ diag: 93:38 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 67:35 note "possible target for call"
//@ diag: 68:51 note "possible target for call"
//@ diag: 94:12 error "reference to non-static member function must be called"
//@ diag: 95:14 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 67:35 note "possible target for call"
//@ diag: 68:51 note "possible target for call"
//@ diag: 96:18 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 67:35 note "possible target for call"
//@ diag: 68:51 note "possible target for call"
//@ diag: 97:18 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 67:35 note "possible target for call"
//@ diag: 68:51 note "possible target for call"
//@ diag: 98:16 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 67:35 note "possible target for call"
//@ diag: 68:51 note "possible target for call"
//@ diag: 99:16 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 67:35 note "possible target for call"
//@ diag: 68:51 note "possible target for call"
//@ diag: 100:26 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 67:35 note "possible target for call"
//@ diag: 68:51 note "possible target for call"
//@ diag: 101:26 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 67:35 note "possible target for call"
//@ diag: 68:51 note "possible target for call"
//@ diag: 102:12 error "reference to non-static member function must be called"
//@ diag: 103:11 error "reference to non-static member function must be called"
//@ diag: 104:30 error "reference to non-static member function must be called"
//@ diag: 105:29 error "reference to non-static member function must be called"
namespace std {
class type_info {};
}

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

  template<class T> constexpr int nz() const { return 90; }
  template<class T, class U> static constexpr int nz(T, U) { return 91; }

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
  (void)noexcept(&s.mix2<int>);
  (void)noexcept((&s.mix2<int>));
  (void)typeid(&s.mix2<int>);
  (void)typeid((&s.mix2<int>));
  (void)__is_lvalue_expr(&s.mix2<int>);
  (void)__is_rvalue_expr(&s.mix2<int>);
  (void)&s.nz<int>;
  (void)s.nz<int>;
  (void)static_cast<void>(&s.nz<int>);
  (void)static_cast<void>(s.nz<int>);
  (void)m1; (void)m2; (void)m3; (void)m4; (void)m5; (void)m6; (void)m7;
  (void)sz; (void)eq;
}
