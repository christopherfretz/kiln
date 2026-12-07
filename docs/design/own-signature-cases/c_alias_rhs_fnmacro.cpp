// kind: alias
// paste: using T = long;
int g;
using T = int;
#define ID(t) t
namespace P {
  namespace plan_bad { using T = long; }
  namespace N { void f(int); void f(long); }
  /*Q*/
  using T2 = ID(T);
}
void P::N::f(P::T2 x) { g = 1; }
int main() { P::N::f(5); return g == 1 ? 0 : 1; }
