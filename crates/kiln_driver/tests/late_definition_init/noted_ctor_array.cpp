struct F { double d = 1.0 / 0.0; int k = 2; };
extern F f[2];
struct G { F x[2]; int z = 1; };
extern G g;
enum E { A, B };
struct N { int e = (int)(E)5; int k = 2; };
extern N n[2];
int seen = [] {
  int volatile *a = &f[1].k, *b = &g.z, *c = &n[1].k;
  return *a * 9 + *b * 3 + *c;
}();
F f[2];
G g;
N n[2];
int main() { return seen * 10 + f[1].k + g.z + n[1].k; }
