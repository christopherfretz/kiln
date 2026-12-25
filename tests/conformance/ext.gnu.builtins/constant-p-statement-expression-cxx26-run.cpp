// WP-5909: a contract assertion and an expansion statement in the statement
// expression `__builtin_constant_p` asks about count as side effects: the
// operand is not constant and not evaluated.
//@ expect: run
//@ std: c++26
//@ args: -O1 -Wno-everything
//@ skip(clang): clang 22 has neither contracts nor expansion statements
//@ stdout: 0 0 0 0
extern "C" int printf(const char *, ...);
int calls;
bool call() { return ++calls; }
#define ASK(name, ...)                                                         \
  static inline __attribute__((always_inline)) int name(int a) {               \
    return __builtin_constant_p(__VA_ARGS__);                                  \
  }
ASK(assertion, ({ contract_assert(call()); a; }))
ASK(expansion, ({ template for (auto x : {1, 2}) call(); a; }))
ASK(plain_expansion, ({ template for (auto x : {1, 2}) ; a; }))
int main() {
  printf("%d %d %d ", assertion(3), expansion(3), plain_expansion(3));
  printf("%d\n", calls);
}
