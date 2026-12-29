namespace old {
inline int g() {
  // i and c share storage.

  union { int i; char c; };
  i = 7;
  return i;
}
int counter() {
  /* one for all calls */ static union { int n; char first; };
  return ++n + first;
}
}
int main() { return old::g() - 7; }
