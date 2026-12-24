struct X { static constexpr bool v = true, w = true; };
template<class T> concept C1 = T::v; template<class T> concept C2 = C1<T> && T::w;
#define ALL(PICK, TAG) template<PICK T> int *begin(T); template<PICK T> int *end(T); int use(X t, TAG) { int n = 0; for (int i : t) n += i; return n; }
ALL(C1, int)
ALL(C2, long)
