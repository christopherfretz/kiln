template<C1 T> int *begin(T); template<C1 T> int *end(T);
int use(X t, int) { int n = 0; for (int i : t) n += i; return n; }
