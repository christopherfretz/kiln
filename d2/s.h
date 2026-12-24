template<C2 T> int *begin(T); template<C2 T> int *end(T);
int use(X t, long) { int n = 0; for (int i : t) n += i; return n; }
