//@ std: c++20
//@ args: -Wno-unevaluated-expression
// WP-5656: a statement expression in the operand of a `typeid` is not evaluated
// when the operand is not a glvalue of polymorphic class type ([expr.typeid]/3),
// or when the `typeid` is itself unevaluated: what it names is not instantiated.
// Every definition here is ill-formed once instantiated.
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
  (void)typeid(({ sink(vr<int>); sink(vo<int>); sink(f<int>(n)); n; }));
  (void)typeid(({ vr<int>; &f<int>(n); }));
  (void)typeid(({ if (n) sink(A<int>::r); for (;;) sink(A<int>::o); 1; }));
  (void)typeid(({ (void)typeid(vr<int>); (void)typeid(*({ &f<int>(n); })); N{}; }));
  (void)sizeof(typeid(*({ sink(vr<int>); &f<int>(n); })));
  [&] { (void)typeid(({ sink(vr<int>); sink(f<int>(n)); n; })); }();
}
template<class T> void in_template(T n) {
  (void)typeid(({ sink(vr<T>); sink(vo<T>); sink(f<T>(n)); n; }));
  (void)sizeof(typeid(*({ sink(vr<T>); sink(A<int>::o); &f<int>(1); })));
}
template void in_template(int); template void in_template(long);
template<class T> void not_instantiated(T n) { (void)typeid(*({ sink(vo<int>); &f<int>(1); })); }
