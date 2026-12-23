//@ std: c++20
//@ args: -Wno-unevaluated-expression
//@ skip(clang): takes the initializer of a capture or of a local variable for evaluated, whatever is around it
// WP-5656: the initializer of a capture is a subexpression of its lambda-expression
// ([intro.execution]/2), so in the operand of a `typeid` that is not a glvalue of
// polymorphic class type it is unevaluated ([expr.typeid]/3): what it names is not
// instantiated. Every definition here is ill-formed once instantiated. A lambda with a
// capture-default captures it all the same: [expr.prim.lambda.capture]/7 ignores the
// effect of a `typeid`, but of no other unevaluated operand. GCC agrees, and so
// does clang outside an instantiated template (docs/status/deviations.md).
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); }; struct N { int i; };
template<class T> struct Never { static_assert(sizeof(T) == 0); static P p; static P &rp; };
template<class T> P &vr = Never<T>::rp;
template<class T> P vo = Never<T>::p;
template<class T> P &f(int) { return Never<T>::p; }
template<class T> struct A { static P &r; static P o; };
template<class T> P &A<T>::r = Never<T>::rp;
template<class T> P A<T>::o = Never<T>::p;
template<class T> struct X { int i; X(int i) : i(i) { Never<T> n; } };
void sink(P &);

void function(int n) {
  (void)typeid([&m = vr<int>] { });
  (void)typeid([m = &f<int>(n), k = X<int>(n)] { return m; });
  (void)typeid(({ [&m = A<int>::r] { sink(m); }(); 1; }));
  (void)typeid(({ P &q = vr<int>; X<int> x(n); &q; }));
  (void)sizeof(typeid(([&m = vr<int>] { }(), f<int>(n))));
}
void lambda(int n) {
  auto none = [] { (void)typeid([m = n] { return m; }); (void)typeid(({ int k = n; k; })); };
  auto init = [&] { (void)typeid([m = n] { return m; }); };
  auto variable = [&] { (void)typeid(({ int k = n; k; })); };
  auto generic = [&](auto x) { (void)typeid(({ auto k = n + x; k; })); };
  const int c = 1;
  auto constant = [&](auto) { (void)typeid([m = c] { return m; }); };
  auto other = [&] { (void)sizeof([m = n] { return m; }); (void)typeid([m = sizeof(n)] { return m; }); };
  static_assert(sizeof(none) == 1 && sizeof(other) == 1);
  static_assert(sizeof(init) == sizeof(int *) && sizeof(variable) == sizeof(int *) && sizeof(generic) == sizeof(int *) &&
                sizeof(constant) == sizeof(int *));
}
template<class T> void in_template(T n) {
  (void)typeid([&m = vr<T>, k = X<T>(n)] { });
}
template void in_template(int); template void in_template(long);
