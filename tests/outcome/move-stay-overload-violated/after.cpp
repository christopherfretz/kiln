namespace app {
int f(unsigned char) { return 1; }
int f(int) { return 2; }
int f(char) { return 3; }
}
using app::f;
int calls(char x, unsigned char y) {
  return f(x) + f(y) + f(4);
}
