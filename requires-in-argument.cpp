template <class T, bool N> using firstn = T;
template <class A, class U> firstn<A, requires { typename U::t; }> f(A);
decltype(f<int, int>(0)) *y;
