#include <typeinfo>
struct B { virtual ~B(); };
template<class T> B& f() { static_assert(sizeof(T)==0); static B b; return b; }
template<class T> constexpr bool bad() { static_assert(sizeof(T)==0); return true; }
