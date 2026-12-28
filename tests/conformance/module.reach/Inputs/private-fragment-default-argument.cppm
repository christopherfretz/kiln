export module private_default;
export {
namespace n {
int f(int, int);
int f(long);
extern int a[];
} // namespace n
struct B {
  int m(int, int);
  int m(long);
};
int inside_function();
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
int inside_function() { return n::f(0); }
int inside_bound() { return sizeof(n::a) / sizeof(int); }
