// The same attempt at two points with different outcomes (completeness).
struct X;
template<class T, int = sizeof(T)> int f(T*);
long f(...);
static_assert(__is_same(decltype(f((X*)0)), long));
struct X { };
#ifdef PROOF
static_assert(__is_same(decltype(f((X*)0)), int));
#endif
