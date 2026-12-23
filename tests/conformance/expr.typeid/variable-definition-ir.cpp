//@ expect: ir
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -Wno-potentially-evaluated-expression -Wno-unevaluated-expression
//@ diag: 32:55 warning "instantiation of variable 'A<int>::u' required here, but no definition is available"
// WP-5656: the definitions an evaluated `typeid` instantiates are emitted as
// clang emits them, and a reference is read as a plain use would read it: one
// whose initializer is a constant expression through its referent, one whose
// initializer the operand itself instantiates, or that is not constant, through
// the variable. A variable without a definition stays a declaration.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); int m; }; struct Q : P {}; struct W { P a; P b; };
extern Q gq; P &mk(int); P &id(P &); const std::type_info &use(const std::type_info &);
template<class T> struct A {
  static P o; static P &r; static P &rc; static inline P &irc = gq; static inline P io;
  static constexpr P &cr = gq; static P u; static P &ur; static W w;
};
template<class T> P A<T>::o;
template<class T> P &A<T>::r = mk(1);
template<class T> P &A<T>::rc = gq;
template<class T> W A<T>::w;
template<class T> P vo; template<class T> P &vr = mk(2); template<class T> P &vrc = gq;
template<> P &vr<char> = mk(3);
extern template struct A<short>;

const std::type_info &f1() { return typeid(A<int>::o); }
const std::type_info &f2() { return typeid(id(A<int>::io)); }
const std::type_info &f3() { return typeid(A<int>::r); }
const std::type_info &f4() { return typeid(A<int>::rc); }
const std::type_info &f5() { return typeid(A<int>::rc); }
const std::type_info &f6() { return typeid(A<int>::irc); }
const std::type_info &f7() { return typeid(A<int>::cr); }
const std::type_info &f8() { return typeid(id(A<int>::u)); }
const std::type_info &f9() { return typeid(A<int>::ur); }
const std::type_info &g1(A<long> a, A<long> *p) { use(typeid(a.r)); return typeid(p->w.b); }
const std::type_info &g2() { return typeid(vo<int>); }
const std::type_info &g3() { use(typeid(vr<int>)); return typeid(vrc<int>); }
const std::type_info &g4() { return typeid(vr<char>); }
const std::type_info &g5() { return typeid(A<short>::r); }
const std::type_info &g6(const std::type_info &t = typeid(vr<long>)) { return t; }
const std::type_info &g7() { return g6(); }
template<class T> const std::type_info &h() { use(typeid(vr<int>)); return typeid(id(vo<unsigned>)); }
template const std::type_info &h<int>();
template const std::type_info &h<long>();
unsigned long n1() { return sizeof(typeid(vr<float>)) + sizeof(typeid(id(A<float>::o))); }
