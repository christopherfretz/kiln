namespace old {
int f(unsigned char) { return 1; }
int f(int) { return 2; }
int f(char) { return 3; }
}
int calls(char x, unsigned char y) {
  return old::f(x) + old::f(y) + old::f(4);
}
