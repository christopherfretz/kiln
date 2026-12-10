consteval int sq(int x){return x*x;} int g;
template<class T> constexpr int a(T){return sq(g);}
struct S { template<class T> constexpr int m(T) const {return sq(g);} };
int n;
void h(){
  auto p1 = a<int>;
  auto p2 = &S::m<int>;
  int r = (&a<int>)(n);
  (void)&a<int>;
}
