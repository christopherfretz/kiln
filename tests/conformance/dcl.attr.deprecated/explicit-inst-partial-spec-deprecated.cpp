// [dcl.attr.deprecated]/4, [temp.inst], [temp.explicit], [temp.spec.partial] (WP-4982):
// A class template specialization takes `deprecated`/`unavailable` from its
// primary template on template-id use while `SpecKind::Undeclared` (clang
// `CheckTemplateIdType` `InstantiateAttrsForDecl`) and when instantiated from
// the primary template itself. An explicit instantiation definition or
// declaration matching a non-deprecated partial specialization does not acquire
// the primary's deprecation unless an earlier undeclared template-id use copied
// it, and an explicit specialization drops any attribute inherited while
// `SpecKind::Undeclared`.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 69:1 warning "'TQ<char *>' is deprecated: prim"
//@ diag: 56:28 note "'TQ<char *>' has been explicitly marked deprecated here"
//@ diag: 70:1 warning "'TQ<char *>' is deprecated: prim"
//@ diag: 56:28 note "'TQ<char *>' has been explicitly marked deprecated here"
//@ diag: 71:1 warning "'TQ<char *>' is deprecated: prim"
//@ diag: 56:28 note "'TQ<char *>' has been explicitly marked deprecated here"
//@ diag: 72:1 warning "'TQ<int *>' is deprecated: prim"
//@ diag: 56:28 note "'TQ<int *>' has been explicitly marked deprecated here"
//@ diag: 74:1 warning "'TQ<int *>' is deprecated: prim"
//@ diag: 56:28 note "'TQ<int *>' has been explicitly marked deprecated here"
//@ diag: 75:1 warning "'TQ<double *>' is deprecated: prim"
//@ diag: 56:28 note "'TQ<double *>' has been explicitly marked deprecated here"
//@ diag: 77:1 warning "'TQ<double *>' is deprecated: prim"
//@ diag: 56:28 note "'TQ<double *>' has been explicitly marked deprecated here"
//@ diag: 81:1 warning "'TQ<long>' is deprecated: prim"
//@ diag: 56:28 note "'TQ<long>' has been explicitly marked deprecated here"
//@ diag: 83:1 warning "'TQ<short>' is deprecated: prim"
//@ diag: 56:28 note "'TQ<short>' has been explicitly marked deprecated here"
//@ diag: 84:1 warning "'TQ<short>' is deprecated: prim"
//@ diag: 56:28 note "'TQ<short>' has been explicitly marked deprecated here"
//@ diag: 94:1 warning "'Q<long>' is deprecated: q"
//@ diag: 87:28 note "'Q<long>' has been explicitly marked deprecated here"
//@ diag: 96:1 warning "'Q<short>' is deprecated: q"
//@ diag: 87:28 note "'Q<short>' has been explicitly marked deprecated here"
//@ diag: 109:9 warning "'I<char *>' is deprecated: in"
//@ diag: 100:30 note "'I<char *>' has been explicitly marked deprecated here"
//@ diag: 110:9 warning "'I<char *>' is deprecated: in"
//@ diag: 100:30 note "'I<char *>' has been explicitly marked deprecated here"
//@ diag: 111:9 warning "'I<char *>' is deprecated: in"
//@ diag: 100:30 note "'I<char *>' has been explicitly marked deprecated here"
//@ diag: 113:9 warning "'I<int>' is deprecated: in"
//@ diag: 100:30 note "'I<int>' has been explicitly marked deprecated here"
//@ diag: 115:9 warning "'I<short>' is deprecated: in"
//@ diag: 100:30 note "'I<short>' has been explicitly marked deprecated here"
//@ diag: 117:9 warning "'IFwd<int>' is deprecated: ifwd"
//@ diag: 102:30 note "'IFwd<int>' has been explicitly marked deprecated here"
//@ diag: 119:9 warning "'IFwd<short>' is deprecated: ifwd"
//@ diag: 102:30 note "'IFwd<short>' has been explicitly marked deprecated here"
//@ diag: 123:1 warning "'Y<int>' is deprecated: early"
//@ diag: 122:28 note "'Y<int>' has been explicitly marked deprecated here"
//@ diag: 126:1 warning "'Y<char>' is deprecated: early"
//@ diag: 122:28 note "'Y<char>' has been explicitly marked deprecated here"
//@ diag: 128:1 warning "'Y<char>' is deprecated: spec"
//@ diag: 127:21 note "'Y<char>' has been explicitly marked deprecated here"
template<class T> struct [[deprecated("prim")]] TQ {};
template<class T> struct TQ<T*> {};

// Explicit instantiations matching a non-deprecated partial specialization do
// not inherit the primary template's deprecation.
template struct TQ<long*>;
TQ<long*> x1;
extern template struct TQ<short*>;
TQ<short*> x2;
TQ<short*>* x2p;

// Undeclared template-id uses copy the primary's deprecation and retain it
// through implicit or subsequent explicit instantiation.
TQ<char*>* c1;
TQ<char*> c2;
TQ<char*>* c3;
TQ<int*>* p_before_ei;
template struct TQ<int*>;
TQ<int*> x3;
TQ<double*>* p_before_ext;
extern template struct TQ<double*>;
TQ<double*> x4;

// Explicit instantiations matching the primary template keep its deprecation.
template struct TQ<long>;
TQ<long> p1;
extern template struct TQ<short>;
TQ<short> p2;
TQ<short>* p2p;

// Forward-declared deprecated primary with plain partial and plain definition.
template<class T> struct [[deprecated("q")]] Q;
template<class T> struct Q<T*> {};
extern template struct Q<int*>;
Q<int*>* q1;
Q<int*> q2;
template<class T> struct Q {};
template struct Q<long>;
Q<long> q3;
extern template struct Q<short>;
Q<short> q4;

// Member class template: primary deprecated + non-deprecated partial.
template<class T> struct O {
  template<class U> struct [[deprecated("in")]] I {};
  template<class U> struct I<U*> {};
  template<class U> struct [[deprecated("ifwd")]] IFwd;
};
template<class T> template<class U> struct O<T>::IFwd {};
template struct O<int>::I<int*>;
O<int>::I<int*> y1;
extern template struct O<int>::I<short*>;
O<int>::I<short*> y2;
O<int>::I<char*>* yc1;
O<int>::I<char*> yc2;
O<int>::I<char*>* yc3;
template struct O<int>::I<int>;
O<int>::I<int> y3;
extern template struct O<int>::I<short>;
O<int>::I<short> y4;
template struct O<int>::IFwd<int>;
O<int>::IFwd<int> y5;
extern template struct O<int>::IFwd<short>;
O<int>::IFwd<short> y6;

// Explicit specialization drops deprecation inherited while undeclared.
template<class T> struct [[deprecated("early")]] Y {};
Y<int>* yp1;
template<> struct Y<int> {};
Y<int>* yp2;
Y<char>* ycp1;
template<> struct [[deprecated("spec")]] Y<char> {};
Y<char>* ycp2;
