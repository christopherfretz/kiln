namespace legacy {
int f(char) { return 1; }
int f(int) { return 2; }
int f(unsigned char) { return 3; }
}
namespace acme { int f(long) { return 4; } }
int use(char a, unsigned char b) {
  return legacy::f(a) + legacy::f(1) + legacy::f(b) + acme::f(1L);
}
