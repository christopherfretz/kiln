// A failure that is not a lookup failure: a deleted function is selected.
struct X {};
#ifdef PROOF
int g(X);
#else
int g(X) = delete;
#endif
template<class T> decltype(g(T())) f(T);
long f(...);
static_assert(__is_same(decltype(f(X{})), long));
