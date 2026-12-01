#ifdef POST
namespace acme { char f(long); int f(int); }
void g() { using acme::f; static_assert(sizeof(f(0L)) == 1); }
#else
namespace acme { char f(long); }
namespace legacy { int f(int); }
void g() { using legacy::f; static_assert(sizeof(f(0L)) == sizeof(int)); }
#endif
