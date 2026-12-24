// The address of an element is a constant, its value read through it once the
// array is complete.
int peek();
int early = peek();
struct R {
  int a;
  constexpr R(const int &x) : a(x) {}
};
struct P {
  int a;
  constexpr P(const int *p) : a(p[1]) {}
};
struct Q {
  const int *p;
  constexpr Q(const int *q) : p(q) {}
};
extern const int a[];
const int &r = a[1];
const int *p = a + 1;
namespace N {
extern const int b[];
Q q(b + 1);
R v(b[1]);
P w(b);
extern const int b[] = {3, 4, 5};
}
extern const int a[] = {3, 4, 5};
int peek() { return r + *p + *N::q.p + N::v.a + N::w.a; }
int main() { return early * 10 + peek(); }
