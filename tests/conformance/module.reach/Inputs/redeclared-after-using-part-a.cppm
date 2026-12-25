export module redeclared_parts:a;
export extern "C++" {
namespace n {
int f(int, int);
int f(long);
} // namespace n
namespace q {
using n::f;
}
struct B {
  int m(int, int);
  int m(long);
};
struct D : B {
  using B::m;
};
}
