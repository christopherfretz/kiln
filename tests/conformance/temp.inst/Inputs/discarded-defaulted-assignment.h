// Members whose assignment operators are not constexpr, in class templates
// that default their own.
extern "C" int printf(const char *, ...);
int order[16], n;
int start(int i) { return order[n++] = i; }
template <int N> int v = start(N);
template <int N> struct Member {
  int i = 0;
  Member() = default;
  Member(const Member &) = default;
  Member &operator=(const Member &) { i = v<N>; return *this; }
  Member &operator=(Member &&) { i = v<N + 1>; return *this; }
};
template <int N> struct Both {
  Member<N> m;
  Both &operator=(const Both &) = default;
  Both &operator=(Both &&) = default;
};
template <int N> struct Copy {
  Member<N> m;
  Copy &operator=(const Copy &) = default;
};
template <int N> struct Derived : Both<N> {
  Derived &operator=(const Derived &) = default;
  Derived &operator=(Derived &&) = default;
};
template <class T> T &&move(T &t) { return static_cast<T &&>(t); }

inline int discarded() {
  if constexpr (false) {
    Both<1> a, b;
    a = b;
    a = move(b);
    Copy<3> c, d;
    c = d;
    c = move(d);
    Derived<5> e, f;
    e = f;
    e = move(f);
  }
  return 0;
}
int used() {
  Both<11> a, b;
  a = b;
  a = move(b);
  return a.m.i;
}

int main() {
  int bad = n != 2 || order[0] + order[1] != 23;
  if (bad)
    for (int i = 0; i < n; ++i) printf("%d ", order[i]);
  return bad;
}
