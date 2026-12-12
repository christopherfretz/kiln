#include "prelude1589.h"
template <class T> using RdV = IC<bool, T::val>;
template <class T> using RdS = IC<bool, T::s == 1>;
template <class T> using RdF = IC<bool, T::f() == 1>;
template <class T> using RdC = IC<bool, IsC<T>::value>;
template <class T> using RdI = IC<bool, T::In::v == 1>;
template <class T> using RdM = IC<bool, T::template MC<int>::v == 1>;
template <class T> using RdE = IC<bool, (int)T::E::e == 1>;
template <class T> using RdT = IC<bool, T::template sdt<int> == 1>;
// o1: X9a twin: class instantiated before the out-of-line static data member definition
template <class T> struct OC { static const int s; template <class U> struct MC; enum class E : int; template <class U> static const int sdt; struct In; static constexpr int f(); };
using ocm = OC<char>;
constexpr int ocz = sizeof(OC<char>);
template <class T> constexpr int OC<T>::s = SN<long>::v;
using o1 = RdS<ocm>;
template <class T> template <class U> struct OC<T>::MC : SN<long> {};
using o2 = RdM<ocm>;
template <class T> enum class OC<T>::E : int { e = SN<long>::v };
using o3 = RdE<ocm>;
template <class T> template <class U> constexpr int OC<T>::sdt = SN<long>::v;
using o4 = RdT<ocm>;
template <class T> struct OC<T>::In : SN<long> {};
using o5 = RdI<ocm>;
template <class T> constexpr int OC<T>::f() { return SN<long>::v; }
using o6 = RdF<ocm>;
// o7: member class template named (as a type) before its out-of-line definition
using ocmc = OC<char>::MC<int>;
template <class T> using RdV1 = IC<bool, T::v == 1>;
using o7 = RdV1<ocmc>;
// o8: class template defined after its name was formed: head default irrelevant, base from a missed choice
template <class T> struct FD;
using fdm = FD<char>;
template <class T> struct FD : SN<long> {};
using o8 = RdV1<fdm>;
// o9: partial specialization's body (not head), name formed before
template <class T, class U> struct FP;
using fpm = FP<char, int>;
template <class T> struct FP<T, int> : SN<long> {};
using o9 = RdV1<fpm>;
// o10: variable template: specialization named in a class before a redeclaration defines it
template <class T> extern const int ve;
template <class T> struct HV { static constexpr int get() { return ve<T>; } };
using hvm = HV<char>;
template <class T> constexpr int ve = SN<long>::v;
template <class T> using RdG = IC<bool, T::get() == 1>;
using o10 = RdG<hvm>;
#ifdef VALUES
VAL(o1) VAL(o2) VAL(o3) VAL(o4) VAL(o5) VAL(o6) VAL(o7) VAL(o8) VAL(o9) VAL(o10)
#endif
