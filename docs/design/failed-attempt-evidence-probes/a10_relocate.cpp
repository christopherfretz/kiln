// The tooling's pattern: the template is relocated, the failure is the same.
struct X { using other = int; };
#ifdef PROOF
namespace to { template<class T> typename T::type f(T, typename T::other = 0); }
using to::f;
#else
namespace from { template<class T> typename T::type f(T, typename T::other = 0); }
using from::f;
#endif
long f(...);
static_assert(__is_same(decltype(f(X{})), long));
