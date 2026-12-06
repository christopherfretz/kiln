// One attempt identity at two points of the unit: it fails, then fails
// elsewhere (plain) or succeeds (PROOF).
namespace n { struct X {}; }
template<class T> decltype(g(T()), h(T())) f(T);
long f(...);
static_assert(__is_same(decltype(f(n::X{})), long));
namespace n { int g(X);
#ifdef PROOF
int h(X);
#endif
}
#ifdef PROOF
static_assert(__is_same(decltype(f(n::X{})), int));
#else
static_assert(__is_same(decltype(f(n::X{})), long));
#endif
