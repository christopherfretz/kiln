export module redeclared_private_inside;
export {
namespace n {
int f(int, int);
int f(long);
extern int a[];
} // namespace n
namespace q {
using n::f;
using n::a;
} // namespace q
struct B {
  int m(int, int);
  int m(long);
};
struct D : B {
  using B::m;
};
int inside_namespace();
int inside_member();
int inside_bound();
}
module :private;
namespace n {
int f(int, int b = 5) { return b; }
int f(long) { return 2; }
int a[3] = {};
} // namespace n
int B::m(int, int b = 5) { return b; }
int B::m(long) { return 2; }
int inside_namespace() { return q::f(0); }
int inside_member() { return D().m(0); }
int inside_bound() { return sizeof(q::a) / sizeof(int); }
