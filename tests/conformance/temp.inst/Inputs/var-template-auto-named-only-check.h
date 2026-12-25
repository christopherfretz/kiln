// The including half of var-template-auto-named-only.h.
#define USE(I) (plain<I> + inl<I> + constant<I> + ref<I> + kept<I> + M::in<I>)
using N2 = decltype USE(2);
using N4 = decltype USE(4);
int u1() { return USE(1); }
int v5() { return USE(5); }
int u7() { return USE(7); }
int main() {
  if (u1() != 6 || u2() != 12 || u5() != 30 || v5() != 30 || u6() != 36 || u7() != 42) return 1;
  for (int i = 0; i < 8; ++i)
    if (started[i] != (i == 0 || i == 3 || i == 4 ? 0 : 6)) return 10 + i;
  return 0;
}
