struct B {};
auto h(B);
template<class T> struct Inject { Inject(T); friend auto h(T) { return 1; } };
namespace legacy { void f(Inject<B>); }
namespace acme { void f(int); 
#ifndef POST
using legacy::f;
#endif
}
void k() { acme::f(0); }            // selects acme::f(int) either way
int v = h(B{});                     // needs Inject<B> instantiated
