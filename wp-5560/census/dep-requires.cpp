using info = decltype(^^int);
struct S { int a; }; template<info R> struct G { };
template<class T> concept Q = requires { typename G<^^T::a>; };
template<class T> concept QC = requires { &T::a; };
static_assert(Q<S> && !Q<int>);
static_assert(QC<S> && !QC<int>);
template<class T> requires (^^T::a != ^^int) int k(T); 
int z = sizeof(k(S{}));
