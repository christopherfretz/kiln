// The same for an array that this unit never completes.
extern "C" const int storage[3];
const int storage[3] = {3, 4, 5};
extern const int a[] asm("storage");
struct C {
  const int &r;
  constexpr C(const int &x) : r(x) {}
};
struct A {
  const int &r;
};
C constructed(a[1]);
A aggregate{a[1]};
A two[2] = {{a[1]}, {a[2]}};
int main() { return constructed.r + aggregate.r + two[1].r; }
