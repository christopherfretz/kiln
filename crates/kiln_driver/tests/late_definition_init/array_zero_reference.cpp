// An array of 0 elements has an end, which its first element is past: bound to
// a reference member by a constructor, it is no constant (level 22).
int peek();
int early = peek();
struct C {
  const int &r;
  constexpr C(const int &x) : r(x) {}
};
int z[0];
C constructed(z[0]);
constexpr int allocated(int n) {
  int *p = new int[n];
  C c(*p);
  (void)c;
  delete[] p;
  return 5;
}
int none = allocated(0);
int one = allocated(1);
int peek() { return (&constructed.r == z) + none + 2 * one; }
int main() { return early; }
