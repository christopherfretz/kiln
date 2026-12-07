// kind: alias
// paste: using T = long;
int g;
using T = int;
namespace P {
  namespace plan_bad { using T = long; }
  namespace N { void f(int); void f(long); }
  /*Q*/
  struct W { T m; };
  using T2 = decltype(W::m);
}
void P::N::f(P::T2 x) { g = 1; }
int main() { P::N::f(5); return g == 1 ? 0 : 1; }
