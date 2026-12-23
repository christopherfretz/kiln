using info = decltype(^^int);
struct L2 { int i, j; };
template<class T> consteval bool a(T p) { int loc = 0; T dl = p; struct L { int m; }; auto [x, y] = L2{1, 2};
  constexpr info r1 = ^^p;
  constexpr info r2 = ^^loc;
  constexpr info r3 = ^^dl;
  constexpr info r4 = ^^x;
  constexpr info r5 = ^^L::m;
  constexpr info r6 = ^^L;
  int c1 = p, c2 = loc, c3 = dl, c4 = x; auto c5 = &L::m; L c6;
  return r1 != r2 && r3 != r4 && r5 != r6; }
static_assert(a<int>(1));
