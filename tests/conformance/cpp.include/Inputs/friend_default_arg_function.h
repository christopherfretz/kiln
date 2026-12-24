int both(int, int);
template <class T> struct A { friend int both(T, int = 1) { return 1; } };
template <class T> struct B { friend int late(T, int = 1) { return 1; } };
int early(int, int);
