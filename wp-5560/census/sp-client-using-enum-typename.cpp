using info = decltype(^^int);
template<int N> struct Bq { enum E { E1 = 1 }; };
template<class T> int g(T t) { using enum [: ^^typename Bq<sizeof(t)>::E :]; return E1; }
int z = g(1);
