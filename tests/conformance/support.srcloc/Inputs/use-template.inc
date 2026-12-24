// The uses of use-template.h's initializers, as constants and at run time.
extern "C" int printf(const char *, ...);
static int values, wrong;
static void check(const char *what, int got, int want) {
  ++values;
  if (got != want) { ++wrong; printf("%s: %d, expected %d\n", what, got, want); }
}
#define ROW(want, ...) \
  { constexpr int k = __VA_ARGS__; check("constant " #__VA_ARGS__, k, want); \
    int v = __VA_ARGS__; check(#__VA_ARGS__, v, want); }
#line 1000
int main() {
  ROW(12, Plain<int>{}.o)
  ROW(7800, Plain<int>{}.l)
  ROW(7800, Plain<int>{}.s)
  ROW(12, Member<S, int>{}.o)
  ROW(7800, Member<S, int>{}.l)
  ROW(7800, Member<S, int>{}.s)
  ROW(7800, Member<S, long>{}.l)
  ROW(12, Braced<S, int>{}.o)
  ROW(7800, Braced<S, int>{}.l)
  ROW(7800, Braced<S, int>{}.s)
  ROW(7800, Bound<int>{}.l)
  ROW(7800, Element<int>{}.l)
  ROW(7812, Braced<S, int>{}.p.o + Braced<S, int>{}.p.l)
  ROW(7812, Braced<S, int>{}.q.o + Braced<S, int>{}.q.l)
  ROW(7000, Text<char>{}.l)
  ROW(12, Anonymous<S>{}.o)
  ROW(12, Constructed<S, int>().o)
  ROW(7800, Constructed<S, int>().l)
  ROW(7800, Constructed<S, int>().s)
  ROW(15612, function(S{}, 1))
  ROW(7812, listed(S{}, 1))
  ROW(15612, Class::member(S{}, 1))
  ROW(12, Template<S>().v)
  ROW(7800, Template<S>((int *)nullptr).v)
  ROW(12, Template<S>::member())
  ROW(7812, Template<S>::nested(1))
  ROW(12, Outer<S, int>{}.m.o)
  ROW(7800, Outer<S, int>{}.m.l)
  ROW(7800, Outer<S, int>{}.m.s)
  ROW(15612, Outer<S, int>{}.f)
  ROW(15612, lambda<S, int>())
  ROW(15612, generic(S{}, 1))
  ROW(15612, local<S, int>())
  ROW(15612, local_constructor<S, int>())
  ROW(15612, local_member<S, int>())
  ROW(20, Around<S>{}.o)
  ROW(8, early_offset())
  ROW(7800, early_new())
  ROW(12, Twice<S, int>{}.o)
  ROW(7800, Twice<S, int>{}.s)
  check("Larger", Larger<Count>{}.n, 4);
  check("Smaller", Smaller<Count>{}.n, 4);
  check("larger", larger(Count{}), 4);
  check("smaller", smaller(Count{}), 4);
  printf("%d values, %d wrong\n", values, wrong);
}
