// Itanium ABI 5.1.5: the return type of a function template specialization
// is mangled as the type the alias names, `_Z1fI1AElPT_`, when the alias
// argument is an instantiation-dependent expression with a value: clang 19
// and 22 (kiln at clang compat 22 does not yet, WP-5863; WP-5845).
//@ expect: ir
//@ requires: clang<22
//@ std: c++17
template <class...> using V = void;
template <bool, class T> struct E {};
template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
struct A { int x; };
template <class T> Et<sizeof(V<decltype(T::x)> *) != 0, long> f(T *) { return 0; }
template <class T> Et<true, long> h(T *) { return 0; }
template <class T> long k(T *) { return 0; }
template <class T> Et<sizeof(V<decltype(T::x)> *) != 0, T *> p(T *) { return 0; }
template <class T> void a(T *, Et<sizeof(V<decltype(T::x)> *) != 0, long> *) {}
// The substitution of this alias checks access, so no use shares its type.
class Ow {
  template <class T> struct Z { private: using type = T; friend class Ow; };
public:
  template <bool B, class T> using P = typename E<B, typename Z<T>::type>::type;
};
template <class T> Ow::P<sizeof(V<decltype(T::x)> *) != 0, long> w(T *) { return 0; }
A x;
long l;
long u() { a(&x, &l); return f(&x) + h(&x) + k(&x) + (p(&x) == 0) + w(&x); }
