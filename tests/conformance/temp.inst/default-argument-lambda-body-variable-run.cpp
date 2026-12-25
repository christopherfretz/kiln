// [temp.inst]/8, [basic.def.odr]/8 (WP-6492): the body of a lambda in the default
// argument of a function whose template parameters are all `auto`. clang 22 takes the
// body for ordinary code: what it names is used where it is written, whether a call uses
// the default argument, gives the argument or is never made. With a written head
// or as a member it is part of the template, and so it is before clang 22, but
// for a function whose first template parameter is an `auto` pack (not here: kiln starts
// nothing for it at 19). A body with a variable of its own is left out: clang 22
// rejects it.
//@ expect: run
//@ std: c++20
//@ skip(gcc): GCC 14 and 16 use A<&v<N>> everywhere and v<N> only at a call
extern "C" int printf(const char *, ...);
int started[64];
int start(int i) {
  ++started[i];
  return i;
}
template <int N> int v = start(N);
template <int N> int f() { return v<N>; }
template <int *P> struct A { int x = 1; };
template <int (*)()> struct F { int x = 1; };
template <class T> concept Any = true;

// 1-20: started before clang 22 in none of these, from clang 22 on in all.
int called(auto, int i = [] { return A<&v<1>>{}.x; }()) { return i; }
int given(auto, int i = [] { return A<&v<2>>{}.x; }()) { return i; }
int never(auto, int i = [] { return A<&v<3>>{}.x; }()) { return i; }
int read_given(auto, int i = [] { return v<4>; }()) { return i; }
int read_never(auto, int i = [] { return v<5>; }()) { return i; }
int function_never(auto, int i = [] { return f<6>(); }()) { return i; }
int address(auto, int i = [] { return F<&f<7>>{}.x; }()) { return i; }
int nested(auto, int i = [] { return [] { return A<&v<8>>{}.x; }(); }()) { return i; }
int trailing(auto, int i = []() -> int { return A<&v<9>>{}.x; }()) { return i; }
int returned(auto, int (*i)() = [] { return A<&v<10>>{}.x; }) { return i(); }
int constrained(Any auto, auto, int i = [] { return A<&v<11>>{}.x; }()) { return i; }
// Local classes in the body; clang 22 crashes on a call that uses the default argument.
int local_class(auto, int i = [] {
  struct Local {
    int m() { return A<&v<18>>{}.x; }
  };
  return Local().m();
}()) { return i; }
int lambdas() {
  auto in_function = [](auto, int i = [] { return A<&v<12>>{}.x; }()) { return i; };
  auto not_called = [](auto, int i = [] { return A<&v<13>>{}.x; }()) { return i; };
  (void)not_called;
  struct Local {
    int m() {
      return [](auto, int i = [] { return A<&v<14>>{}.x; }()) { return i; }(0);
    }
  };
  return in_function(0) + Local().m();
}
auto at_namespace = [](auto, int i = [] { return A<&v<15>>{}.x; }()) { return i; };
int local_default(auto, int i = [] {
  struct Local {
    int m(int j = [] { return A<&v<19>>{}.x; }()) { return j; }
  };
  return Local().m();
}()) { return i; }
// In a class only a lambda's own default argument: in the initializer of a member or a
// static member, and in the default argument of a member function that is no template.
struct Initializer {
  static inline auto shared = [](auto, int i = [] { return A<&v<20>>{}.x; }()) { return i; };
  int k = [](auto, int i = [] { return A<&v<16>>{}.x; }()) { return i; }(0);
  int m(int i = [](auto, int j = [] { return A<&v<17>>{}.x; }()) { return j; }(0)) { return i; }
};

// 21-29: started at neither.
template <class T> int written(T, int i = [] { return A<&v<21>>{}.x; }()) { return i; }
template <class T> int mixed(T, auto, int i = [] { return A<&v<22>>{}.x; }()) { return i; }
template <class T> int written_never(T, int i = [] { return v<23>; }()) { return i; }
struct Member {
  int abbreviated(auto, int i = [] { return A<&v<24>>{}.x; }()) { return i; }
  template <class T> int head(T, int i = [] { return A<&v<25>>{}.x; }()) { return i; }
  friend int befriended(Member, auto, int i = [] { return A<&v<26>>{}.x; }()) { return i; }
  int never(auto, int i = [] { return v<27>; }()) { return i; }
};
int generic(auto, int i = [](auto) {
  struct Local {
    int m() { return A<&v<29>>{}.x; }
  };
  return 1;
}(0)) { return i; }
template <class T> int variable = [] { return A<&v<28>>{}.x; }();

// 31-34: a variable that the body reads, and a call of the default argument:
// once, at both.
int read(auto, int i = [] { return v<31>; }()) { return i; }
template <class T> int written_read(T, int i = [] { return v<32>; }()) { return i; }
struct Reads {
  int m(auto, int i = [] { return v<33>; }()) { return i; }
};
int dependent(auto x, int i = [] { return v<33 + sizeof(decltype(x))>; }()) { return i; }

int main() {
  int sum = called(0) + called('a') + called(0) + given(0, 1) + read_given(0, 4) + address(0) +
            nested(0) + trailing(0) + returned(0) + constrained(0, 0) + lambdas() +
            at_namespace(0) + local_class(0, 1) + local_default(0, 1) +
            Initializer::shared(0) + generic(0, 1) + written(0) + mixed(0, 0) +
            Member().abbreviated(0) + Member().head(0) + befriended(Member(), 0) + variable<int> +
            Initializer().k + Initializer().m();
  int reads = read(0) + read('a') + written_read(0) + Reads().m(0) + dependent('a');
  int bad = sum != 28 || reads != 31 + 31 + 32 + 33 + 34;
  if (bad) printf("sum %d reads %d\n", sum, reads);
  for (int i = 1; i < 64; ++i) {
    int want = (i <= 20 && __clang_major__ >= 22) || (i >= 31 && i <= 34);
    if (started[i] != want) {
      printf("%d started %d times\n", i, started[i]);
      bad = 1;
    }
  }
  return bad;
}
