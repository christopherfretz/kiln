// The rows of use-array-new-unbuilt{,-pch,-module,-module-image}-run.cpp.
extern "C" int printf(const char *, ...);
static void row(const char *name, int v) {
  printf("%s %d %d %d\n", name, v, built, gone);
  built = gone = 0;
}
#line 1000
int main() {
  row("full", two(SomeUses{}.list));
  row("full argument", two(some()));
  row("full never", two(NeverUses{}.list));
  row("full never argument", two(never()));
  Member *m = MemberUses{}.list;
  int v = m[0].n.v * 10 + m[1].n.v;
  delete[] m;
  row("full member", v);
  BothUses b{};
  row("both", two(b.full) * 10000 + four(b.part));
#line 2000
  row("part", four(SomeUses{}.list));
  row("part argument", four(some()));
}
