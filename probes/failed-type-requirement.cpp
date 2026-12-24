struct Y { using x = int; }; template <bool B> struct S { using type = int; };
template <class T, class O> struct G { typename S<requires { typename T::nope; typename O::x; }>::type s; }; G<Y, Y> g;
