namespace old { int f(char) { return 3; } }
namespace app {
int f(unsigned char) { return 1; }
int f(int) { return 2; }
}
int calls(char x, unsigned char y) {
  return old::f(x) + app::f(y) + app::f(4);
}
