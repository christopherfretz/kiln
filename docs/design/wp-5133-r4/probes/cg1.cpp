template<int* P> struct X { static int* get() { return P; } };
template<class T> int* f() { static int s; return X<&s>::get(); }
template<class T> int* g() { static int s; X<&s> x; return x.get(); }
int* p1 = f<int>();
int* p2 = f<long>();
int* p3 = g<int>();
