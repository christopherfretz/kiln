namespace legacy { int f(char) { return 1; } }
namespace acme {
int f(long) { return 4; }
int f(int) { return 2; }
int f(unsigned char) { return 3; }
}
int use(char a, unsigned char b) {
  return legacy::f(a) + acme::f(1) + acme::f(b) + acme::f(1L);
}
