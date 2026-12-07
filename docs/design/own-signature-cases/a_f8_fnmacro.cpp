// kind: alias
// paste: using T = long;
int g;
using T = int;
#define ALIAS(n, t) using n = t;
namespace P {
  namespace plan_bad { using T = long; }
  namespace N { void f(int); void f(long); }
  /*Q*/
  ALIAS(T2, T)
}
void P::N::f(P::T2 x) { g = 1; }
int main() { P::N::f(5); return g == 1 ? 0 : 1; }
