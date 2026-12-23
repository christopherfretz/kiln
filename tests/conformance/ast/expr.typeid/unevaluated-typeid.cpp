//@ expect: ast
//@ std: c++20
// WP-5656: the names of a polymorphic operand are odr-uses only when its
// `typeid` is evaluated: in `noexcept` they stay
// `non_odr_use_unevaluated`, also when an evaluated `typeid` is around the
// unevaluated operand, and a `typeid` in the operand of an evaluated one is
// evaluated with it.
namespace std { class type_info { public: virtual ~type_info(); const char *name() const; }; }
struct P { virtual int v(); }; struct C : P { P m; void f(); };
P &g(int); P &h(const char *); P &k(bool);
template<class T> P &r = g(1);
void uses(int n, C &c) {
  (void)typeid(g(n));
  (void)noexcept(typeid(g(n)));
  (void)noexcept(typeid(c.m));
  (void)typeid(c); c.v();
  (void)typeid(h(typeid(g(n)).name()));
  (void)typeid(k(noexcept(typeid(g(n)))));
  (void)noexcept(typeid(h(typeid(g(n)).name())));
  (void)typeid(r<int>);
  (void)noexcept(typeid(r<long>));
}
void lambdas(int n, C &c) {
  (void)[&] { (void)typeid(g(n)); (void)typeid(c.m); (void)noexcept(typeid(g(n))); };
  (void)[=] { (void)typeid(g(n)); };
}
void C::f() { (void)[&] { (void)typeid(m); }; (void)[&] { (void)noexcept(typeid(m)); }; }
