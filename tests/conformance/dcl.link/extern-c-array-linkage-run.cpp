// [basic.link]/3.2, [basic.type.qualifier]/3, [dcl.link]/6: qualifiers
// reach the element through both array dimensions and alias sugar.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ exit: 0

using Matrix = int[2][3];
using ConstRow = const int[3];
using VolatileMatrix = volatile int[2][3];

extern "C" {
namespace A {
  const Matrix local = {{1}};
  const VolatileMatrix shared = {{4}};
}
namespace B {
  ConstRow local[2] = {{2}};
  extern const volatile int shared[2][3];
}
}

const Matrix *first() { return &A::local; }
const Matrix *second() { return &B::local; }

int main() {
  return (*first())[0][0] != 1 || (*second())[0][0] != 2 ||
         first() == second() || &A::shared != &B::shared ||
         B::shared[0][0] != 4;
}
