// kind: fn
// paste: int h(S);
int g;
template<class X> char h(X);
template<class X> constexpr int vt = sizeof(h(X{}));
namespace P {
  struct S {};
  namespace plan_bad { int h(S); }
  namespace N { void f(int (&)[1]); void f(int (&)[4]); }
  /*Q*/
}
void P::N::f(int (&a)[vt<P::S>]) { g = a[0]; }
int main() { int arr[1] = {7}; P::N::f(arr); return g == 7 ? 0 : 1; }
