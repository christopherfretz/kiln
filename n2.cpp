struct X { static constexpr bool v = true, w = true; };
template<class T> concept C1 = T::v; template<class T> concept C2 = C1<T> && T::w;
#define PICK C1
#define TAG int
template<PICK T> int *begin(T); template<PICK T> int *end(T);
int use(X t, TAG) { int n = 0; for (int i : t) n += i; return n; }
#undef PICK
#undef TAG
#define PICK C2
#define TAG long
template<PICK T> int *begin(T); template<PICK T> int *end(T);
int use(X t, TAG) { int n = 0; for (int i : t) n += i; return n; }
