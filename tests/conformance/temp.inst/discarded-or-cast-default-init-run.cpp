// [stmt.if]/2, [temp.inst]/11 (WP-6439): what a default argument or default
// member initializer names is started by a use outside a discarded statement
// (from clang 22 on), and by a use outside the check of a cast with a
// value-dependent operand in a template's definition: also when both hold,
// through another default initializer, and when the variable is named as a
// template argument. A later use starts what the first one left; for a template
// argument after a discarded use see discarded-default-init-argument-later-run.cpp.
//@ expect: run
//@ std: c++20
extern "C" int printf(const char *, ...);
bool started[80];
int start(int n) {
  started[n] = true;
  return n;
}
template <int N> int v = start(N);
template <int *> struct Address { int one = 1; };
template <int N> int f() { return v<N>; }
template <int (*)()> struct Function { int one = 1; };

// Argument<N> names v<N>, v<N + 1> as a template argument, v<N + 2> in the
// function template it calls and v<N + 3> in one that is a template argument.
template <int N> struct Argument {
  int m;
  Argument(int, int a = v<N>, int b = Address<&v<N + 1>>{}.one, int c = f<N + 2>(),
           int d = Function<&f<N + 3>>{}.one)
      : m(a + b + c + d) {}
};
template <int N> struct Member {
  int x;
  int a = v<N>, b = Address<&v<N + 1>>{}.one, c = f<N + 2>(), d = Function<&f<N + 3>>{}.one;
};
template <int N> struct Nested {
  int m;
  Nested(int, int a = Member<N>(1).a) : m(a) {}
};
template <int N> struct Within {
  int x;
  int m = Argument<N>(1).m;
};

inline void discarded() {
  if constexpr (false) {
    (void)(Argument<0>)(1);
    (void)(Member<4>)(1);
    (void)(Nested<8>)(1);
    (void)(Within<12>)(1);
    (void)(Argument<16>)(1);
    (void)(Member<20>)(1);
    (void)(Nested<24>)(1);
    (void)(Within<28>)(1);
  }
}
template <int I> void cast() {
  (void)(Argument<32>)(I);
  (void)(Member<36>)(I);
  (void)(Nested<40>)(I);
  (void)(Within<44>)(I);
  (void)(Argument<48>)(I);
  (void)(Member<52>)(I);
  (void)(Nested<56>)(I);
  (void)(Within<60>)(I);
  if constexpr (false) {
    (void)(Argument<64>)(I);
    (void)(Member<68>)(I);
    (void)(Nested<72>)(I);
    (void)(Within<76>)(I);
  }
}
int later() {
  return Argument<16>(1).m + Member<20>(1).a + Nested<24>(1).m + Within<28>(1).m +
         Argument<48>(1).m + Member<52>(1).a + Nested<56>(1).m + Within<60>(1).m;
}
int main() {
  int bad = 0;
  for (int i = 0; i < 80; ++i) {
    if (i >= 16 && i < 32 && i % 2)
      continue;
    bool want = (i >= 16 && i < 32) || (i >= 48 && i < 64) || (i < 16 && __clang_major__ < 22);
    if (started[i] != want) {
      printf("%d %s\n", i, want ? "not started" : "started");
      bad = 1;
    }
  }
  return bad;
}
