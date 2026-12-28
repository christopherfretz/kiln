template <class U> int both(U, int);
template <class T> struct A { template <class U> friend int both(U, int = 1) { return 1; } };
template <class T> struct B { template <class U> friend int late(U, int = 1) { return 1; } };
template <class U> int early(U, int);
