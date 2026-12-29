int f(int v) {
  union { int c; char d; };
  c = 0;
  union { int a; char b; };
  a = v;
  return a;
}
