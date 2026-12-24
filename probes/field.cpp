struct Y { using x = int; }; template <bool B> struct S { using type = int; };
template <class T, class O> struct G { typename S<requires { requires sizeof(T) == 1; typename O::x; }>::type s; }; G<long, Y> g;
