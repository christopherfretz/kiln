int f(int v) {
  union { int a; char b; };
  a = v;
  return a;
}
