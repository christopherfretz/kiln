// Which variables start because the definition of a template that nothing
// instantiates names a constructor defaulted in a class template.
extern "C" int printf(const char *, ...);
int order[64], n;
int start(int i) { return order[n++] = i; }
template <int N> struct Reg {
  static int id;
};
template <int N> int Reg<N>::id = start(N);
struct Plain {
  int k;
  Plain() { k = 1; }
};
// Not constexpr before C++20: `z` stays uninitialized.
template <int N> struct Node {
  const int *id = &Reg<N>::id;
  int z;
  Node() = default;
};
// Not constexpr: a member's constructor is not.
template <int N> struct WithPlain {
  const int *id = &Reg<N>::id;
  Plain p;
  WithPlain() = default;
};
// A written exception specification needs no initializer.
template <int N> struct NoThrow {
  const int *id = &Reg<N>::id;
  Plain p;
  NoThrow() noexcept = default;
};
template <int N> struct MayThrow {
  const int *id = &Reg<N>::id;
  Plain p;
  MayThrow() noexcept(false) = default;
};
template <int N> struct Outer {
  WithPlain<N> w;
  Outer() = default;
};
template <int N> struct Derived : WithPlain<N> {
  Derived() = default;
};
// A copy or move constructor's specification reads no initializer, and
// what the member's constructor names is its definition's.
template <int N> struct Copied {
  const int *id = &Reg<N>::id;
  Copied() noexcept {}
  Copied(const Copied &) { id = &Reg<N + 1>::id; }
};
template <int N> struct Copy {
  Copied<N> c;
  Copy() noexcept;
  Copy(const Copy &) = default;
  Copy(Copy &&) = default;
};
extern Copy<20> source;

template <class T> int never(T) {
  Node<1> a;
  WithPlain<2> b;
  NoThrow<3> c;
  MayThrow<4> d;
  Outer<5> e;
  Derived<6> f;
  (void)WithPlain<7>();
  WithPlain<8> *g = new WithPlain<8>;
  Copy<20> h(source), i(static_cast<Copy<20> &&>(source));
  return 0;
}
template <class T> struct Never {
  int member() {
    WithPlain<9> a;
    return *a.id;
  }
};
auto lambda = [](auto) { return *WithPlain<10>().id; };
#if __cplusplus >= 201703L
inline int discarded() {
  if constexpr (false) (void)[](auto) { return *NoThrow<11>().id; };
  return 0;
}
#endif

// Later uses do not move the start.
int later() { return Reg<13>::id + Reg<12>::id; }
template <class T> int before(T) {
  WithPlain<14> a;
  return *a.id;
}
int use() { return Reg<15>::id + before(0); }

int main() {
  constexpr int want[] = {1, 2, 5, 6, 7, 8, 9, 10, 13, 12, 14, 15};
  constexpr int count = sizeof want / sizeof *want;
  int bad = n != count;
  for (int i = 0; i < count; ++i) bad |= order[i] != want[i];
  if (bad)
    for (int i = 0; i < n; ++i) printf("%d ", order[i]);
  return bad;
}
