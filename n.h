template<PICK T> int *begin(T); template<PICK T> int *end(T);
int use(X t, TAG) { int n = 0; for (int i : t) n += i; return n; }
