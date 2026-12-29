int f(int v) {
  union { int i; short s; };
  i = v;
  return s;
}
