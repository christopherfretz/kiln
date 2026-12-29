int f(int v) {
  union { short s; int i; };
  i = v;
  return s;
}
