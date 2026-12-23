template <int N> struct Tag { friend constexpr int flag(Tag); };
template <int N> struct Inj { friend constexpr int flag(Tag<N>) { return 30; } };
template <int N> struct Use { static constexpr int n = N; };
int in_static_assert() {
  const int v = flag(Tag<1>{});
  Inj<1> inj;
  static_assert(v == 30);
  return v;
}
int in_template_argument() {
  const int v = flag(Tag<2>{});
  Inj<2> inj;
  return Use<v>::n;
}
int in_case(int n) {
  const int v = flag(Tag<3>{});
  Inj<3> inj;
  switch (n) {
  case v:
    return 1;
  }
  return 0;
}
int in_constexpr() {
  const int v = flag(Tag<4>{});
  Inj<4> inj;
  constexpr int w = v;
  return w;
}
int not_captured() {
  const int v = flag(Tag<5>{});
  Inj<5> inj;
  auto l = [] { return v; };
  return l();
}
int in_local_class() {
  const int v = flag(Tag<6>{});
  Inj<6> inj;
  struct L {
    int m() { return v; }
  };
  return L().m();
}
char in_narrowing() {
  const int v = flag(Tag<7>{});
  Inj<7> inj;
  char c{v};
  return c;
}
int ok() {
  Inj<8> inj;
  const int v = flag(Tag<8>{});
  static_assert(v == 30);
  char c{v};
  return Use<v>::n + [] { return v; }() + c;
}
