// kind: alias
// paste: using T = long;
int g;
using T = int;
namespace P {
  namespace plan_bad { using T = long; }
  namespace N { void f(int); void f(long); }
  /*Q*/
  typedef T T2, T3;
}
void P::N::f(P::T3 x) { g = 1; }
int main() { P::N::f(5); return g == 1 ? 0 : 1; }
