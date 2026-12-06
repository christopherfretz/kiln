// A dependent call with no viable function: PROOF adds an overload.
namespace n { struct X {};
#ifdef PROOF
int g(X);
#endif
}
template<class T> decltype(g(T())) f(T);
long f(...);
static_assert(__is_same(decltype(f(n::X{})), long));
