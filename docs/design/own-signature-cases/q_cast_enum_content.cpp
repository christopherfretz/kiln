// kind: alias
// paste: using T = unsigned;
int g;
using T = int;
namespace P {
  namespace plan_bad { using T = unsigned; }
  namespace N { void f(int (&)[4]); void f(int (&)[8]); }
  /*Q*/
  enum E : T { e0 };
}
void P::N::f(int (&a)[(P::E)-1 < (P::E)0 ? 4 : 8]) { g = a[0]; }
int main() { int arr[4] = {7, 0, 0, 0}; P::N::f(arr); return g == 7 ? 0 : 1; }
