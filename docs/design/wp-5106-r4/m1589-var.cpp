#include "prelude1589.h"
// v1: rejected variable template partial (matrix X8v), two consumers
template <class X, class Y> constexpr bool v1 = false;
template <class X> constexpr bool v1<X, SN<long>::type> = true;
template <class U> using V1 = IC<bool, v1<U, Meta>>; using v1a_ = V1<char>;
template <class U> using V1b = IC<bool, v1<U, Meta> || sizeof(U) == 7>; using v1b_ = V1b<char>;
// v2: ambiguity in one world, two consumers
template <class X, class Y> constexpr bool v2 = false;
template <class X> constexpr bool v2<X, Meta> = true;
template <class X> constexpr bool v2<SN<long>::type, X> = true;
template <class U> using V2 = IC<bool, requires { typename IC<bool, v2<U, Meta>>; }>; using v2a_ = V2<Meta>;
template <class U> using V2b = IC<bool, requires { typename IC<bool, v2<U, Meta>>; } || sizeof(U) == 7>; using v2b_ = V2b<Meta>;
// v3: primary declared without an initializer (not usable in a constant expression), partial rejected
template <class X, class Y> extern const bool v3;
template <class X> constexpr bool v3<X, SN<long>::type> = true;
template <class U> using V3 = IC<bool, requires { typename IC<bool, v3<U, Meta>>; }>; using v3a_ = V3<char>;
template <class U> using V3b = IC<bool, requires { typename IC<bool, v3<U, Meta>>; } || sizeof(U) == 7>; using v3b_ = V3b<char>;
// v4: static data member template partial in a class template
template <class T> struct OV4 { template <class X, class Y> static constexpr bool m = false; template <class X> static constexpr bool m<X, SN<long>::type> = true; };
template <class U> using V4 = IC<bool, OV4<int>::template m<U, Meta>>; using v4a_ = V4<char>;
// v5: out-of-line static data member template partial
template <class T> struct OV5 { template <class X, class Y> static const bool m; };
template <class T> template <class X, class Y> constexpr bool OV5<T>::m = false;
template <class T> template <class X> constexpr bool OV5<T>::m<X, SN<long>::type> = true;
template <class U> using V5 = IC<bool, OV5<int>::template m<U, Meta>>; using v5a_ = V5<char>;
// v6: requires-clause of a variable partial
template <class X, class Y> constexpr bool v6 = false;
template <class X> requires (SN<long>::v == 1) constexpr bool v6<X, Meta> = true;
template <class U> using V6 = IC<bool, v6<U, Meta>>; using v6a_ = V6<char>;
// v7: order: use, then partial, then other specialization
template <class X, class Y> constexpr bool v7 = false;
template <class U> using V7a = IC<bool, v7<U, int>>; using v7a_ = V7a<char>;
template <class X> constexpr bool v7<X, SN<long>::type> = true;
template <class U> using V7b = IC<bool, v7<U, Meta>>; using v7b_ = V7b<char>;
// v8: member variable template partial of an explicitly specialized member template
template <class T> struct OV8 { template <class X, class Y> static constexpr bool m = false; };
template <> template <class X, class Y> constexpr bool OV8<int>::m = false;
template <> template <class X> constexpr bool OV8<int>::m<X, SN<long>::type> = true;
template <class U> using V8 = IC<bool, OV8<int>::m<U, Meta>>; using v8a_ = V8<char>;
#ifdef VALUES
VAL(v1a_) VAL(v1b_) VAL(v2a_) VAL(v2b_) VAL(v3a_) VAL(v3b_) VAL(v4a_) VAL(v5a_) VAL(v6a_) VAL(v7a_) VAL(v7b_) VAL(v8a_)
#endif
