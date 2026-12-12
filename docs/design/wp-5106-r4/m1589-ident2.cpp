#include "prelude1589.h"
// i6: the qualifier picks between specializations of two different templates
template <class T> struct A6 { static const int s; };
template <class T> struct B6 { static const int s; };
template <class T> constexpr int A6<T>::s = 0;
template <class T> constexpr int B6<T>::s = 0;
using AB6 = Pick<__is_same(SN<long>::type, Meta), A6<char>, B6<char>>::type;
template <> constexpr int AB6::s = 1;
template <class U> using I6 = IC<bool, A6<U>::s == 1>; using I6x = I6<char>;
// i7: the qualifier picks between two non-template classes; member function
struct MA7 { static constexpr bool f(); }; struct MB7 { static constexpr bool f(); };
using AB7 = Pick<__is_same(SN<long>::type, Meta), MA7, MB7>::type;
using BA7 = Pick<__is_same(SN<long>::type, Meta), MB7, MA7>::type;
constexpr bool AB7::f() { return true; }
constexpr bool BA7::f() { return false; }
template <class U> using I7 = IC<bool, (U(), MA7::f())>; using I7x = I7<char>;
#ifdef VALUES
VAL(I6x) VAL(I7x)
#endif
