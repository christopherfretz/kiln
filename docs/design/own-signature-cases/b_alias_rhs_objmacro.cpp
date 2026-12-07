// kind: alias
// paste: using T = long;
int g;
using T = int;
#define TT T
namespace P {
  namespace plan_bad { using T = long; }
  namespace N { void f(int); void f(long); }
  /*Q*/
  using T2 = TT;
}
void P::N::f(P::T2 x) { g = 1; }
int main() { P::N::f(5); return g == 1 ? 0 : 1; }
