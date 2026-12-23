//@ expect: compile-fail
//@ std: c++20
//@ diag: 17:29 error "variable 'n' cannot be implicitly captured in a lambda with no capture-default specified"
//@ diag: 17:27 warning "expression with side effects will be evaluated despite being used as an operand to 'typeid'"
//@ diag: 18:54 warning "expression with side effects will be evaluated despite being used as an operand to 'typeid'"
//@ diag: 19:40 error "reference to local variable 'n' declared in enclosing function 'f'"
//@ diag: 19:38 warning "expression with side effects will be evaluated despite being used as an operand to 'typeid'"
//@ diag: 22:39 error "'this' cannot be implicitly captured in this context"
// WP-5658: a name that an evaluated `typeid` odr-uses and that cannot be
// captured is diagnosed where it is written, before the warning about the
// operand's side effects. Nothing is captured, and nothing is wrong, in an
// unevaluated operand.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); }; struct N {};
P &g(int); N &h(int);
void f(int n) {
  (void)[] { (void)typeid(g(n)); };
  (void)[] { (void)typeid(h(n)); (void)sizeof(typeid(g(n))); };
  struct L { void m() { (void)typeid(g(n)); (void)typeid(h(n)); } };
}
struct C : P {
  void f() { (void)[] { (void)typeid(*this); }; (void)[] { (void)sizeof(typeid(*this)); }; }
};
