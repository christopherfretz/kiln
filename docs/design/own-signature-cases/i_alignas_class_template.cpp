// kind: alias
// paste: using T = long;
int g;
using T = int;
template<class X> struct Box {};
namespace P {
  namespace plan_bad { using T = long; }
  namespace N { void f(Box<int>); void f(Box<long>); }
  /*Q*/
  struct W { using type = T; };
}
void P::N::f(Box<P::W::type> x) { g = 1; }
int main() { P::N::f(Box<int>{}); return g == 1 ? 0 : 1; }
