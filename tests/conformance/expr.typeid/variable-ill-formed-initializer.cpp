//@ expect: compile-fail
//@ std: c++20
//@ args: -Wno-potentially-evaluated-expression
//@ strict-diags
//@ diag: 25:27 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 30:34 note "in instantiation of variable template specialization 'vr<int>' requested here"
//@ diag: 28:32 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 32:51 note "in instantiation of static data member 'A<int>::r' requested here"
//@ diag: 27:77 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 34:51 note "in instantiation of static data member 'A<int>::ir' requested here"
//@ diag: 25:27 error "type 'long' cannot be used prior to '::' because it has no members"
//@ diag: 36:61 note "in instantiation of variable template specialization 'vr<long>' requested here"
//@ diag: 26:26 error "type 'char' cannot be used prior to '::' because it has no members"
//@ diag: 31:34 note "in instantiation of variable template specialization 'vo<char>' requested here"
//@ diag: 29:31 error "type 'char' cannot be used prior to '::' because it has no members"
//@ diag: 33:54 note "in instantiation of static data member 'A<char>::o' requested here"
//@ diag: 27:107 error "type 'char' cannot be used prior to '::' because it has no members"
//@ diag: 35:52 note "in instantiation of static data member 'A<char>::io' requested here"
//@ diag: 26:26 error "type 'long' cannot be used prior to '::' because it has no members"
//@ diag: 37:58 note "in instantiation of variable template specialization 'vo<long>' requested here"
// WP-5656: the definition an evaluated `typeid` instantiates is checked. The
// ill-formed initializers were accepted.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); };
template<class T> P &vr = T::nope;
template<class T> P vo = T::nope;
template<class T> struct A { static P &r; static P o; static inline P &ir = T::nope; static inline P io = T::nope; };
template<class T> P &A<T>::r = T::nope;
template<class T> P A<T>::o = T::nope;
const std::type_info &a = typeid(vr<int>);
const std::type_info &b = typeid(vo<char>);
const std::type_info &c() { return typeid(A<int>::r); }
const std::type_info &d(A<char> x) { return typeid(x.o); }
const std::type_info &e() { return typeid(A<int>::ir); }
const std::type_info &f() { return typeid(A<char>::io); }
template<class T> const std::type_info &g() { return typeid(vr<long>); }
const std::type_info &h(const std::type_info &t = typeid(vo<long>)) { return t; }
const std::type_info &i() { return h(); }
