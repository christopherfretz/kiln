// new T[n][2]{{a, b}} with n greater than the written rows: every element of
// each remaining row is initialized from {} ([expr.new]/20, [dcl.init.aggr]/5).
#include <cstdio>
#include <new>
int made, gone;
struct Y { int v; Y(int i = 7) : v(i) { ++made; } Y(const Y &o) : v(o.v) { ++made; } ~Y() { ++gone; } };
struct T { Y a; };
void g(int n) {
  T(*p)[2] = new T[n][2]{{T{Y(1)}, T{Y(2)}}};
  std::printf("made %d of %d\n", made, 2 * n);
  delete[] p;
  std::printf("destroyed %d\n", gone);
}
int main() { g(3); }
