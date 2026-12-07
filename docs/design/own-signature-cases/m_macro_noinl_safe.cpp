// kind: alias
// paste: using U = long;
int g;
using T = int;
#define NOINL __attribute__((noinline))
namespace P {
  namespace plan_bad { using U = long; }
  namespace N { void f(int); void f(long); }
  /*Q*/
}
NOINL void P::N::f(T x) { g = 1; }
int main() { P::N::f(5); return g == 1 ? 0 : 1; }
