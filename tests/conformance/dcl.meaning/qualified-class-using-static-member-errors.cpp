// [dcl.meaning.general]/3, [class.static.data]/3: an out-of-line static data
// member or member variable-template definition (or explicit specialization of
// a class template's static data member) cannot bind to a base or
// dependent-base member introduced only by a class-scope using-declaration
// (WP-5521). Reduced from real code.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ args: -ferror-limit=0
//@ diag: 52:9 error "no member named 's' in 'D1'"
//@ diag: 57:9 error "no member named 's' in 'D2'"
//@ diag: 59:9 error "no member named 's' in 'E2'"
//@ diag: 60:9 error "no member named 'f' in 'E2'"
//@ diag: 66:9 error "no member named 's' in 'C3'"
//@ diag: 69:12 error "no member named 's' in 'PrivD'"
//@ diag: 73:13 error "no member named 's' in 'ChainE'"
//@ diag: 76:15 error "no member named 's' in 'NoUsingD'"
//@ diag: 81:14 error "no member named 'u' in 'AnonDer'"
//@ diag: 84:14 error "redefinition of 'a' as different kind of symbol"
//@ diag: 83:30 note "previous definition is here"
//@ diag: 93:32 error "no member named 's' in 'DepD<T>'"
//@ diag: 94:32 error "no member named 'f' in 'DepD<T>'"
//@ diag: 95:32 error "no member named 'Ty' in 'DepD<T>'"
//@ diag: 100:46 error "no member named 's' in 'NestedOuter::Inner'"
//@ diag: 106:31 error "no member named 'vt' in 'VtbDer'"
//@ diag: 110:55 error "no member named 'vt' in 'DepVtbDer<T>'"
//@ diag: 114:30 error "no member named 's' in 'ExplDer<int>'"
//@ diag: 119:16 error "no member named 'e' in 'EnumTyDer'"
//@ diag: 120:16 error "no member named 'Ty' in 'EnumTyDer'"
//@ diag: 123:16 error "redefinition of 'e' as different kind of symbol"
//@ diag: 122:27 note "previous definition is here"
//@ diag: 124:16 error "redefinition of 'Ty' as different kind of symbol"
//@ diag: 122:42 note "previous definition is here"
//@ diag: 127:48 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 50:24 note "target of using declaration"
//@ diag: 127:34 note "using declaration"
//@ diag: 128:48 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 50:24 note "target of using declaration"
//@ diag: 128:35 note "conflicting declaration"
//@ diag: 129:78 error "redefinition of 's' as different kind of symbol"
//@ diag: 129:64 note "previous definition is here"
//@ diag: 134:13 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 132:31 note "target of using declaration"
//@ diag: 133:34 note "using declaration"
//@ diag: 140:24 error "no function template matches function template specialization 'f'"
//@ diag: 141:55 error "friend declaration of 'f' does not match any declaration in 'FnDer'"
//@ diag: 142:14 note "in instantiation of template class 'FriendK<int>' requested here"

// 1. Direct base static data member via using-declaration.
struct B1 { static int s; };
struct D1 : B1 { using B1::s; };
int D1::s = 7;

// 2. Class template specialization base (static member + member function).
template<class T> struct B2 { static int s; void f(); };
struct D2 : B2<int> { using B2<int>::s; };
int D2::s = 7;
struct E2 : B2<int> { using B2<int>::s; using B2<int>::f; };
int E2::s = 2;
int E2::f = 3;

// 3. Indirect base, private using, chained using-declarations, and inherited without using.
struct A3 { static int s; };
struct B3 : A3 {};
struct C3 : B3 { using A3::s; };
int C3::s = 7;

struct PrivD : B1 { private: using B1::s; };
int PrivD::s = 7;

struct ChainD : B1 { using B1::s; };
struct ChainE : ChainD { using ChainD::s; };
int ChainE::s = 7;

struct NoUsingD : B1 {};
int NoUsingD::s = 7;

// 4. Anonymous union member in base via using vs own anonymous union member.
struct AnonBase { union { int u; }; };
struct AnonDer : AnonBase { using AnonBase::u; };
int AnonDer::u = 7;

struct OwnAnon { union { int a; }; };
int OwnAnon::a = 1;

// 5. Dependent-base using (value, non-static field, and typename) + nested template.
template<class T> struct DepB { static int s; int f; using Ty = int; };
template<class T> struct DepD : DepB<T> {
  using DepB<T>::s;
  using DepB<T>::f;
  using typename DepB<T>::Ty;
};
template<class T> int DepD<T>::s = 2;
template<class T> int DepD<T>::f = 1;
template<class T> int DepD<T>::Ty = 2;

template<class T> struct NestedOuter {
  struct Inner : DepB<T> { using DepB<T>::s; };
};
template<class T> int NestedOuter<T>::Inner::s = 1;

// 6. Base variable template out-of-line definition (non-dependent & dependent)
// and explicit specialization of class template static member through using.
struct VtbBase { template<class T> static int vt; };
struct VtbDer : VtbBase { using VtbBase::vt; };
template<class T> int VtbDer::vt = 1;

template<class T> struct DepVtbBase { template<class U> static int vt; };
template<class T> struct DepVtbDer : DepVtbBase<T> { using DepVtbBase<T>::vt; };
template<class T> template<class U> int DepVtbDer<T>::vt = 1;

template<class T> struct ExplBase { static int s; };
template<class T> struct ExplDer : ExplBase<T> { using ExplBase<T>::s; };
template<> int ExplDer<int>::s = 1;

// 7. Base enumerator and type alias via using vs own enumerator and type alias.
struct EnumTyBase { enum { e = 1 }; using Ty = int; };
struct EnumTyDer : EnumTyBase { using EnumTyBase::e; using EnumTyBase::Ty; };
int EnumTyDer::e = 2;
int EnumTyDer::Ty = 3;

struct OwnEnumTy { enum { e = 1 }; using Ty = int; };
int OwnEnumTy::e = 2;
int OwnEnumTy::Ty = 3;

// 8. In-class conflicts with same-name using-declarations.
struct InClass1 : B1 { using B1::s; static int s; };
struct InClass2 : B1 { static int s; using B1::s; };
template<class T> struct DepInClass : DepB<T> { using DepB<T>::s; static int s; };

// 9. Namespace-scope variable through using-declaration stays rejected.
namespace ns_src { extern int x; }
namespace ns_dst { using ns_src::x; }
int ns_dst::x = 1;

// 10. Explicit specialization of base member function template through using,
// and instantiated templated friend naming a base using-declaration.
struct FnBase { template<class T> void f(T); };
struct FnDer : FnBase { using FnBase::f; };
template<> void FnDer::f<int>(int) {}
template<class U> struct FriendK { friend void FnDer::f(U); };
FriendK<int> friend_k_inst;
