// A reference member bound to an element of an array whose bound comes later
// holds its address: the index cannot be past an end that is not known.
int peek();
int early = peek();
extern const int a[];
extern const int m[][2];
struct S {
  int x;
};
extern const S s[];
struct C {
  const int &r;
  constexpr C(const int &x) : r(x) {}
};
struct D : C {
  constexpr D(const int &x) : C(x) {}
};
struct A {
  const int &r;
};
struct B {
  int i;
  A a;
};
constexpr const int &same(const int &x) { return x; }
C constructed(a[1]);
C copied = C(a[1]);
const C constant(*(a + 1));
static C internal(a[1]);
inline C weak(a[1]);
D derived(a[1]);
A aggregate{a[1]};
A two[2] = {{a[1]}, {a[2]}};
B nested{1, {a[1]}};
C first(a[0]);
C row(m[1][1]);
C member(s[1].x);
A called{same(a[1])};
A chosen{true ? a[1] : a[2]};
extern const int a[] = {3, 4, 5};
extern const int m[][2] = {{1, 2}, {3, 9}};
extern const S s[] = {{3}, {4}, {5}};
int peek() {
  return constructed.r + copied.r + constant.r + internal.r + weak.r + derived.r + aggregate.r + two[1].r + nested.a.r +
         first.r + row.r + member.r + called.r + chosen.r;
}
int main() { return early; }
