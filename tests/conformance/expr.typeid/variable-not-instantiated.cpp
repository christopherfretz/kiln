//@ std: c++20
//@ args: -Wno-unevaluated-expression
// WP-5656: `typeid` instantiates no variable when its operand is not a glvalue
// of polymorphic class type, or when the `typeid` is itself unevaluated; an
// object is not instantiated either by a default argument no call uses, a
// template that is not instantiated, or a discarded statement. Every
// initializer here is ill-formed once instantiated.
namespace std { class type_info { public: virtual ~type_info(); const char *name() const; }; }
struct P { virtual ~P(); }; struct N { int i; };
template<class T> struct Never { static_assert(sizeof(T) == 0); static P p; static N n; static P &rp; static N &rn; };
template<class T> P vo = Never<T>::p;
template<class T> P &vr = Never<T>::rp;
template<class T> N no = Never<T>::n;
template<class T> N &nr = Never<T>::rn;
template<class T> struct A { static P o; static P &r; static N n; static N &m; static inline P io = Never<T>::p; static inline P &ir = Never<T>::rp; };
template<class T> P A<T>::o = Never<T>::p;
template<class T> P &A<T>::r = Never<T>::rp;
template<class T> N A<T>::n = Never<T>::n;
template<class T> N &A<T>::m = Never<T>::rn;

// Not polymorphic.
const std::type_info &a1 = typeid(no<int>), &a2 = typeid((nr<int>)), &a3 = typeid(A<int>::n), &a4 = typeid(*&A<int>::m);
const std::type_info &a5 = typeid(&vo<int>), &a6 = typeid(&A<int>::r);
const std::type_info &d1(const std::type_info &t = typeid(nr<int>)) { return t; }
const std::type_info &d2(A<int> a, A<int> *p) { auto l = [&] { (void)typeid(a.n); return &typeid(p->m); }; return d1(*l()); }
const std::type_info &d3() { return d1(); }
template<class T> void nondependent() { (void)typeid(nr<int>); (void)typeid(A<int>::m); }
template void nondependent<int>(); template void nondependent<long>();

// Unevaluated, at every depth.
static_assert(sizeof(typeid(vr<int>)) != 0);
static_assert(sizeof(typeid(A<int>::o)) != 0);
static_assert(noexcept(typeid(A<int>::ir)) || true);
decltype(typeid(vo<int>)) b1 = typeid(int);
unsigned long b2 = sizeof(typeid(A<int>::r)) + sizeof(typeid(A<int>::io)) + sizeof(typeid(vr<int>).name());
P &id(const char *);
unsigned long b3 = sizeof(typeid(id(typeid(vr<int>).name())));
const std::type_info &b4 = typeid(id(sizeof(typeid(A<int>::r)) ? "" : nullptr));
template<class T> concept Named = requires { typeid(vr<T>); typeid(A<T>::o); };
static_assert(Named<int>);
template<class T> unsigned long unevaluated() { return sizeof(typeid(vr<T>)) + sizeof(typeid(vr<int>)) + noexcept(typeid(A<T>::r)); }
template unsigned long unevaluated<int>();

// An object, evaluated only if used.
bool c1(const std::type_info &t = typeid(vo<int>), const std::type_info &u = typeid(*&A<int>::o));
template<class T> void c2() { (void)typeid(vo<int>); (void)typeid(A<int>::io); }
void c3() { if constexpr (false) { (void)typeid(vo<int>); (void)typeid(A<int>::o); } }
