struct F { double d = 1.0 / 0.0; int k = 2; };
struct Base : F { F x[2]; };
struct Member { Base b; int z = 1; };
union U { F x[2] = {}; int i; };
struct List { F x[3]; };
F two[2][2];
F braced[2]{};
Base base;
Member member;
U u;
List list{};
List filled = {{F()}};
int h = [] { F *p = new F[2]; int r = p[1].k; delete[] p; return r; }();
int l = [] { F x[2]; return x[1].k; }();
int main() { return two[1][1].k + braced[1].k + base.x[1].k + member.z + u.x[1].k + list.x[2].k + filled.x[2].k + h + l; }
