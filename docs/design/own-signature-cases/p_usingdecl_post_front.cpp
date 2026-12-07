// kind: nsalias
// paste: namespace M = Other;
int g;
namespace M { using T = int; }
namespace Other { using T = long; }
namespace P {
  namespace plan_bad { namespace M = Other; }
  namespace N { void f(int); void f(long); }
  /*Q*/
  using M::T;
}
void P::N::f(P::T x) { g = 1; }
int main() { P::N::f(5); return g == 1 ? 0 : 1; }
