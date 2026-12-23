// control: every initialised variable is held by a statement
struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
struct T2 { int x, y; };
template <class T> int f(int n) {
  int r = 0; static int s = 4; auto [p, q] = T2{1, 2};
  if (int k = n; int j = k + 1) r += j;
  switch (int k = n) { case 1: { int z = k; r += z; } }
  while (int w = n--) { int z = w; r += z; }
  for (int i = 0, m = 2; int c = i < m; ++i) r += c;
  for (int b = 1; int v : gr) r += v + b;
  try { int t = 1; r += t; } catch (int e) { int u = e; r += u; }
  auto l = [cap = n](int a) { int in = a + cap; return in; };
  r += ({ int se = 5; se; });
  return r + p + q + s + l(1);
}
int u = f<int>(1);
