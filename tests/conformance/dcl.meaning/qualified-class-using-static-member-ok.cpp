// [dcl.meaning.general]/3, [class.static.data]/3: valid out-of-line static data
// member, variable template, explicit specialization, explicit instantiation,
// and uninstantiated templated friend forms in classes that also carry
// class-scope using-declarations (WP-5521). Reduced from real code.
//@ expect: run
//@ std: c++20

// 1. Valid twin + own static member beside using of another base member.
struct B1 { static int other; static int s; };
int B1::other = 100;
int B1::s = 200;

struct ValidTwin : B1 { static int t; };
int ValidTwin::t = 7;

struct OwnBesideUsing : B1 { using B1::other; static int s; };
int OwnBesideUsing::s = 11;

// 2. Own static variable template and explicit specialization beside using.
struct OwnVarTmpl : B1 {
  using B1::other;
  template<class T> static int vt;
};
template<class T> int OwnVarTmpl::vt = 1;
template<> int OwnVarTmpl::vt<int> = 2;

// 3. Explicit specialization & explicit instantiation of base variable template
// through using-declaration.
struct BaseVarTmpl { template<class T> static int vt; };
template<class T> int BaseVarTmpl::vt = 3;
struct UseBaseVarTmpl : BaseVarTmpl { using BaseVarTmpl::vt; };
template<> int UseBaseVarTmpl::vt<int> = 4;
template int UseBaseVarTmpl::vt<long>;

// 4. Class template own static member, partial specialization, and explicit
// specialization of class template's own static member beside using.
template<class T> struct BaseT { static int other; static int s; };
template<class T> int BaseT<T>::other = 5;
template<class T> int BaseT<T>::s = 6;

template<class T> struct OwnT : BaseT<T> {
  using BaseT<T>::other;
  static int s;
};
template<class T> int OwnT<T>::s = 8;
template<> int OwnT<int>::s = 9;

template<class T> struct OwnT<T*> : BaseT<T> {
  using BaseT<T>::other;
  static int s;
};
template<class T> int OwnT<T*>::s = 10;

// 5. Explicit instantiation of base static member through using-declaration.
template<class T> struct ExplInstDer : BaseT<T> { using BaseT<T>::s; };
template int ExplInstDer<int>::s;

// 6. Nested class static member while outer class has using of same name.
struct Outer : B1 {
  using B1::s;
  struct Inner { static int s; };
};
int Outer::Inner::s = 12;

// 7. Constexpr (implicitly inline) static member with redundant out-of-class redecl.
struct ConstexprOwn : B1 {
  using B1::other;
  static constexpr int s = 13;
};
constexpr int ConstexprOwn::s;

// 8. Anonymous union/struct beside own static member.
struct WithAnonUnion { union { int a; }; static int s; };
int WithAnonUnion::s = 14;
struct WithAnonStruct { struct { int a; }; static int s; };
int WithAnonStruct::s = 15;

// 9. Using of base enumerator and type alias beside own static member.
struct EnumTyBase { enum { e = 16 }; using Ty = int; };
struct WithEnumTyUsing : EnumTyBase {
  using EnumTyBase::e;
  using EnumTyBase::Ty;
  static int s;
};
int WithEnumTyUsing::s = 17;

// 10. Uninstantiated templated friend naming a base using-declaration stays deferred.
struct FnBase { template<class T> void f(T); };
struct FnDer : FnBase { using FnBase::f; };
template<class U> struct UninstFriendK { friend void FnDer::f(U); };

int main() {
  int sum = ValidTwin::t
          + OwnBesideUsing::s
          + OwnVarTmpl::vt<int> + OwnVarTmpl::vt<long>
          + UseBaseVarTmpl::vt<int> + UseBaseVarTmpl::vt<long>
          + OwnT<long>::s + OwnT<int>::s + OwnT<int*>::s
          + ExplInstDer<int>::s
          + Outer::Inner::s
          + ConstexprOwn::s
          + WithAnonUnion::s + WithAnonStruct::s
          + WithEnumTyUsing::e + WithEnumTyUsing::s;
  // 7+11+2+1+4+3+8+9+10+6+12+13+14+15+16+17 = 148
  return sum == 148 ? 0 : 1;
}
