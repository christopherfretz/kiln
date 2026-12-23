struct S { virtual ~S(); int m; };
template<class T> struct No { static_assert(sizeof(T) == 0, "INST"); static S &r; };
template<class T> struct A { static S &x; }; template<class T> S &A<T>::x = No<T>::r;
static_assert((((void)A<int>::x.m), 1));
