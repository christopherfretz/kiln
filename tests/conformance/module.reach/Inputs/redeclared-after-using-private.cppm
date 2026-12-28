export module redeclared_private;
export {
namespace n {
int f(int, int);
int f(long);
int own(int, int);
extern int a[];
} // namespace n
namespace q {
using n::f;
using n::a;
using n::own;
inline int own(int) { return 7; }
} // namespace q
struct B {
  int m(int, int);
  int m(long);
  int own(int, int);
};
struct D : B {
  using B::m;
  using B::own;
  int own(int) { return 7; }
};
}
module :private;
namespace n {
int f(int, int b = 5) { return b; }
int f(long) { return 2; }
int own(int, int b = 5) { return b; }
int a[3] = {};
} // namespace n
int B::m(int, int b = 5) { return b; }
int B::m(long) { return 2; }
int B::own(int, int b = 5) { return b; }
