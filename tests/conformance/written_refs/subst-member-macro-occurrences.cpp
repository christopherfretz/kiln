// WP-4477 ([temp.inst], [dcl.decl], [temp.spec.partial.match]): macro-spelled
// repeated dependent names in class template bodies, shared multi-declarator
// decl-specifiers, and partial specialization bodies each get their own
// per-specialization row without colliding with earlier members or a partial's
// argument list.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-member-macro-occurrences.refs

template<class...> using Void = void;
template<class A, class B> struct Pair { A first; B second; };
namespace n {
struct S1 { struct X {}; };
struct S2 { struct X {}; };
}

#define PASS(x) x
#define WHOLE typename T::X
#define PAIR(x) Pair<x, x>
#define TY PASS(typename T::X)

template<class T> struct Body {
  PASS(typename T::X) a;
  PASS(typename T::X) b;
  WHOLE c;
  WHOLE d;
  typename T::X plain_first;
  PASS(typename T::X) macro_second;
  PAIR(typename T::X) p1;
  PAIR(typename T::X) p2;
  using U1 = PASS(typename T::X);
  using U2 = PASS(typename T::X);
  auto f1(PASS(typename T::X) x) -> PASS(typename T::X);
  auto f2(PASS(typename T::X) x) -> PASS(typename T::X);
  PASS(typename T::X) (*g1)(PASS(typename T::X)), (*h1)(PASS(typename T::X));
  TY (*g2)(TY), (*h2)(TY);
};

template<class T, class = void> struct Partial {};
template<class T> struct Partial<T, Void<typename T::X>> {
  PASS(typename T::X) m1;
  PASS(typename T::X) m2;
};

template<class T, class = void> struct PartialMacro {};
template<class T> struct PartialMacro<T, Void<PASS(typename T::X)>> {
  PASS(typename T::X) m1;
  PASS(typename T::X) m2;
};

Body<n::S1> b1;
Body<n::S2> b2;
Partial<n::S1> p1;
Partial<n::S2> p2;
PartialMacro<n::S1> pm1;
PartialMacro<n::S2> pm2;
