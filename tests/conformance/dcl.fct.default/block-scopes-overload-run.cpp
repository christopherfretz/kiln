// [dcl.fct.default]/4, [basic.scope.block]: each block has its own default
// arguments of a function. A declaration in a sibling or an inner block
// without a default does not take the one of another block, so a call with one
// argument there is not a call of that function. Two declarations of one block
// share their defaults. The accepted redefinitions:
// block-scopes-redefinition-run.cpp; the rejected side: block-scopes-neg.cpp.
//@ expect: run
//@ stdout: 12 50 13 50 12 50 13 50 12 50 13 50 12 50 13 50 50012 12 23 456
extern "C" int printf(const char *, ...);
constexpr int pick(int, int b) { return b; }
constexpr int pick(long) { return 50; }
constexpr int three(int a, int b, int c) { return a * 100 + b * 10 + c; }

void siblings() {
  { constexpr int pick(int, int = 12); printf("%d ", pick(0)); }
  { constexpr int pick(int, int); constexpr int pick(long); printf("%d ", pick(0)); }
}
void nested() {
  constexpr int pick(int, int = 13);
  printf("%d ", pick(0));
  { constexpr int pick(int, int); constexpr int pick(long); printf("%d ", pick(0)); }
}

// The blocks of an instantiated body are the blocks of the template.
template <class T> void in_template() {
  { constexpr int pick(int, int = 12); printf("%d ", pick(0)); }
  { constexpr int pick(int, int); constexpr int pick(long); printf("%d ", pick(0)); }
  constexpr int pick(T, T = 13);
  printf("%d ", pick(T(0)));
  { constexpr int pick(T, T); constexpr int pick(long); printf("%d ", pick(T(0))); }
}
template <class T> struct Int { using type = int; };
template <class T> void twice() { in_template<typename Int<T>::type>(); }

void in_lambda() {
  constexpr int pick(int, int = 13);
  auto plain = [] {
    { constexpr int pick(int, int = 12); printf("%d ", pick(0)); }
    { constexpr int pick(int, int); constexpr int pick(long); printf("%d ", pick(0)); }
  };
  auto generic = [](auto) {
    constexpr int pick(int, int); constexpr int pick(long);
    printf("%d ", pick(0));
  };
  plain();
  printf("%d ", pick(0));
  generic(1);
}

constexpr int constant() {
  int r = 0;
  { constexpr int pick(int, int = 12); r += pick(0); }
  { constexpr int pick(int, int); constexpr int pick(long); r += 1000 * pick(0); }
  return r;
}
static_assert(constant() == 50012);

// One block: the second declaration takes the default of the first, and may
// add one for another parameter.
void one_block() {
  { constexpr int pick(int, int = 12); constexpr int pick(int, int); printf("%d ", pick(0)); }
  {
    constexpr int three(int, int, int = 3);
    constexpr int three(int, int = 2, int);
    constexpr int three(int, int, int);
    printf("%d ", three(0));
  }
  {
    constexpr int three(int, int, int = 6);
    constexpr int three(int, int = 5, int);
    constexpr int three(int = 4, int, int);
    printf("%d\n", three());
  }
}

int main() {
  siblings();
  nested();
  in_template<int>();
  in_lambda();
  twice<char>();
  printf("%d ", constant());
  one_block();
}
