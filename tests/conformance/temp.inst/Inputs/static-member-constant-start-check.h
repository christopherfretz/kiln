// The including half of static-member-constant-start.h: `B::v` and `C::v` of each
// chain, without and with a use of `A::v`, and how often `e` was called.
extern "C" int printf(const char *, ...);
#define SHOW(N) printf("%d%d %d%d | ", n##N::p(), n##N::q(), n##N::p2(), n##N::q2())
int main() {
  SHOW(1);
  SHOW(2);
  SHOW(3);
  SHOW(4);
  printf("%d %d %d | %d\n", x(), r(), f(), starts);
}
