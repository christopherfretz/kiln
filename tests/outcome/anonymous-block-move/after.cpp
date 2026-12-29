namespace app {
inline int g() {
  union { int i; char c; };
  i = 7;
  return i;
}
int counter() {
  static union { int n; char first; };
  return ++n + first;
}
}
int main() { return app::g() - 7; }
