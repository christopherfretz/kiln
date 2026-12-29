namespace old {
template<class T> int first(T x) {
  if constexpr (sizeof(T) == 8) {
    union { char low; T all; };
    all = x;
    return low;
  }
  union { T value; char bytes[sizeof(T)]; };
  value = x;
  return bytes[0];
}
int sum() {
  int s = 0;
  template for (constexpr int v : {1, 2}) {
    union { char q[v]; short i; };
    i = v;
    s += sizeof(q) + i;
  }
  return s;
}
}
int f() { return old::first(3) + old::first(4L) + old::sum(); }
