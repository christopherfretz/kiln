// The including half of var-template-constant-again-uses.h: `b` and `c` of each chain,
// and how often `e` was called, once for each `a`.
extern "C" int printf(const char *, ...);
#define SHOW(N)                                                                \
  printf("%d%d %d%d %d%d %d%d | ", uqp##N::p(), uqp##N::q(), upq##N::p(), upq##N::q(),\
         puq##N::p(), puq##N::q(), pq##N::p(), pq##N::q())
int main() {
  SHOW(1);
  SHOW(2);
  SHOW(3);
  SHOW(4);
  SHOW(5);
  SHOW(6);
  printf("%d %d %d %d\n", long_q(), long_p(), in_template_r(), in_template_p());
  printf("%d\n", starts);
}
