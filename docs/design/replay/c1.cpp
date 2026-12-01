#ifdef POST
namespace acme { struct A {}; void g(A); }
namespace legacy { using acme::A; }
#else
namespace legacy { struct A {}; }
namespace acme { void g(legacy::A); }
#endif
template<class T> auto f(T t, int) -> decltype(g(t), char()) ;
template<class T> long f(T, long);
#ifdef POST
static_assert(sizeof(f(legacy::A{}, 0)) == 1);
#else
static_assert(sizeof(f(legacy::A{}, 0)) == sizeof(long));
#endif
