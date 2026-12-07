// kind: alias
// paste: using T = long;
int g;
using T = int;
namespace P {
  namespace plan_bad { using T = long; }
  namespace N { void f(int (&)[4]); void f(int (&)[8]); }
  /*Q*/
  struct W { T m; };
  constexpr int K = sizeof(W);
}
void P::N::f(int (&a)[P::K]) { g = a[0]; }
int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }
