using info = decltype(^^int);
int f(int p, int (&arr)[2]) {
  constexpr info a1 = ^^p;
  int c1 = p;
  int loc = 0;
  constexpr info a2 = ^^loc;
  int c2 = loc;
  auto [x, y] = arr;
  constexpr info a3 = ^^x;
  int c3 = x;
  return 0;
}
