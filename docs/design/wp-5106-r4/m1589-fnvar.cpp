#include "prelude1589.h"
// f1: function template: specialization named (unevaluated) before the explicit specialization
template <class X> constexpr bool ef(X) { return false; }
template <class U> using Pre1 = decltype(ef(U{})); using pre1 = Pre1<Meta>;
template <> constexpr bool ef<SN<long>::type>(SN<long>::type) { return true; }
template <class U> using F1 = IC<bool, ef(U{})>; using f1 = F1<Meta>;
// f2: the same with explicit template arguments
template <class X> constexpr bool eg() { return false; }
template <class U> using Pre2 = decltype(eg<U>()); using pre2 = Pre2<Meta>;
template <> constexpr bool eg<SN<long>::type>() { return true; }
template <class U> using F2 = IC<bool, eg<U>()>; using f2 = F2<Meta>;
// f3: variable template: specialization's declaration instantiated before the explicit specialization
template <class X> extern const bool ev;
template <class U> using Pre3 = decltype(ev<U>); using pre3 = Pre3<Meta>;
template <class X> constexpr bool ev = false;
template <> constexpr bool ev<SN<long>::type> = true;
template <class U> using F3 = IC<bool, ev<U>>; using f3 = F3<Meta>;
// f4: member function template of a class: explicit specialization after an unevaluated use
struct MF { template <class X> static constexpr bool f(X) { return false; } };
template <class U> using Pre4 = decltype(MF::f(U{})); using pre4 = Pre4<Meta>;
template <> constexpr bool MF::f<SN<long>::type>(SN<long>::type) { return true; }
template <class U> using F4 = IC<bool, MF::f(U{})>; using f4 = F4<Meta>;
// f5: function reached through a pre-formed class holding the call in a member function body
template <class X> constexpr bool eh(X) { return false; }
template <class X> struct H5 { static constexpr bool get() { return eh(X{}); } };
using h5m = H5<Meta>;
constexpr int h5z = sizeof(H5<Meta>);
template <> constexpr bool eh<SN<long>::type>(SN<long>::type) { return true; }
template <class T> using RdG = IC<bool, T::get()>; using f5 = RdG<h5m>;
// f6: variable reached through a pre-formed class's member function body
template <class X> constexpr bool ew = false;
template <class X> struct H6 { static constexpr bool get() { return ew<X>; } };
using h6m = H6<Meta>;
constexpr int h6z = sizeof(H6<Meta>);
template <> constexpr bool ew<SN<long>::type> = true;
using f6 = RdG<h6m>;
// f7: member of a pre-completed class explicitly specialized, read from a member function body of the same class
template <class X> struct H7 { static const bool s; static constexpr bool get() { return s; } };
template <class X> constexpr bool H7<X>::s = false;
using h7m = H7<Meta>;
constexpr int h7z = sizeof(H7<Meta>);
template <> constexpr bool H7<SN<long>::type>::s = true;
using f7 = RdG<h7m>;
#ifdef VALUES
VAL(f1) VAL(f2) VAL(f3) VAL(f4) VAL(f5) VAL(f6) VAL(f7)
#endif
