// [over.over]/1, [expr.unary.noexcept], [expr.typeid], [expr.ref]/7.3.2:
// `noexcept(e)`, `typeid(e)`, `__is_lvalue_expr(e)`, and `__is_rvalue_expr(e)`
// reject unresolved overload sets (free functions and member template-ids),
// bound member overload sets, single bound member functions, and objectless
// non-static member functions with the same diagnostics as clang, and treat
// them as substitution failures in SFINAE/concept contexts.
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 80:18 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 65:6 note "possible target for call"
//@ diag: 64:6 note "possible target for call"
//@ diag: 81:16 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 65:6 note "possible target for call"
//@ diag: 64:6 note "possible target for call"
//@ diag: 82:18 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 65:6 note "possible target for call"
//@ diag: 64:6 note "possible target for call"
//@ diag: 83:16 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 65:6 note "possible target for call"
//@ diag: 64:6 note "possible target for call"
//@ diag: 84:20 error "reference to non-static member function must be called"
//@ diag: 70:8 note "possible target for call"
//@ diag: 71:8 note "possible target for call"
//@ diag: 85:18 error "reference to non-static member function must be called"
//@ diag: 70:8 note "possible target for call"
//@ diag: 71:8 note "possible target for call"
//@ diag: 86:20 error "reference to non-static member function must be called; did you mean to call it with no arguments?"
//@ diag: 72:8 note "possible target for call"
//@ diag: 73:8 note "possible target for call"
//@ diag: 87:18 error "reference to non-static member function must be called; did you mean to call it with no arguments?"
//@ diag: 72:8 note "possible target for call"
//@ diag: 73:8 note "possible target for call"
//@ diag: 88:20 error "reference to non-static member function must be called; did you mean to call it with no arguments?"
//@ diag: 89:18 error "reference to non-static member function must be called; did you mean to call it with no arguments?"
//@ diag: 90:20 error "reference to non-static member function must be called"
//@ diag: 91:18 error "reference to non-static member function must be called"
//@ diag: 92:21 error "call to non-static member function without an object argument"
//@ diag: 93:19 error "call to non-static member function without an object argument"
//@ diag: 94:18 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 74:25 note "possible target for call"
//@ diag: 75:41 note "possible target for call"
//@ diag: 95:18 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 74:25 note "possible target for call"
//@ diag: 75:41 note "possible target for call"
//@ diag: 96:16 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 74:25 note "possible target for call"
//@ diag: 75:41 note "possible target for call"
//@ diag: 97:16 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 74:25 note "possible target for call"
//@ diag: 75:41 note "possible target for call"
//@ diag: 98:26 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 74:25 note "possible target for call"
//@ diag: 75:41 note "possible target for call"
//@ diag: 99:26 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 74:25 note "possible target for call"
//@ diag: 75:41 note "possible target for call"
//@ diag: 100:28 error "reference to non-static member function must be called; did you mean to call it with no arguments?"
namespace std {
class type_info {};
}

void fo(int);
void fo(double);

struct S {
  void h();
  void h1(int);
  void g(int);
  void g(double);
  void g0();
  void g0(int);
  template<class T> int mix2(T) const { return 50; }
  template<class T, class U> static int mix2(T, U) { return 60; }
};

void test() {
  S s{};
  (void)noexcept(&fo);
  (void)typeid(&fo);
  (void)noexcept(fo);
  (void)typeid(fo);
  (void)noexcept(s.g);
  (void)typeid(s.g);
  (void)noexcept(s.g0);
  (void)typeid(s.g0);
  (void)noexcept(s.h);
  (void)typeid(s.h);
  (void)noexcept(s.h1);
  (void)typeid(s.h1);
  (void)noexcept(S::h);
  (void)typeid(S::h);
  (void)noexcept(&s.mix2<int>);
  (void)noexcept((&s.mix2<int>));
  (void)typeid(&s.mix2<int>);
  (void)typeid((&s.mix2<int>));
  (void)__is_lvalue_expr(&s.mix2<int>);
  (void)__is_rvalue_expr(&s.mix2<int>);
  (void)__is_lvalue_expr(s.h);
}

template<class T> concept C_noexc = requires(S s) { noexcept(&s.mix2<T>); };
template<class T> concept C_tid = requires(S s) { typeid(&s.mix2<T>); };
template<class T> concept C_lval = requires(S s) { __is_lvalue_expr(&s.mix2<T>); };
template<class T> concept C_rval = requires(S s) { __is_rvalue_expr(&s.mix2<T>); };
template<class T> concept C_g_noexc = requires(T t) { noexcept(t.g); };
template<class T> concept C_g_tid = requires(T t) { typeid(t.g); };
template<class T> concept C_h_noexc = requires(T t) { noexcept(t.h); };
template<class T> concept C_h_tid = requires(T t) { typeid(t.h); };
static_assert(!C_noexc<int>);
static_assert(!C_tid<int>);
static_assert(!C_lval<int>);
static_assert(!C_rval<int>);
static_assert(!C_g_noexc<S>);
static_assert(!C_g_tid<S>);
static_assert(!C_h_noexc<S>);
static_assert(!C_h_tid<S>);
