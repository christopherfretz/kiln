// WP-5909: `__builtin_constant_p` of a statement expression has the side
// effects of what its body evaluates: the optimizer answers for one that only
// computes, and one with a call or an assignment is not constant, its operand
// not evaluated. The same for a default member initializer, a lambda's capture
// and an operand that is not selected.
//@ expect: run
//@ std: c++20
//@ args: -O1 -Wno-everything
//@ stdout: 11111111111111 000000000000 0
extern "C" int printf(const char *, ...);
int calls;
int call() { return ++calls; }
volatile int vol = 1;
struct Default { int f = call(); };
struct Destroyed { ~Destroyed() { ++calls; } int v; };
struct Harmless { constexpr ~Harmless() {} int v; };
#define ASK(name, ...)                                                         \
  static inline __attribute__((always_inline)) int name(int a) {               \
    return __builtin_constant_p(__VA_ARGS__);                                  \
  }
ASK(plain, ({ int t = a; t + 1; }))
ASK(nested, ({ int t = ({ int u = a; u; }); t; }))
ASK(branch, ({ int t = a; if (t > 5) t; else 3; t; }))
ASK(loop, ({ while (a > 5) ; for (int i = a; i > 5; ) ; a; }))
ASK(cases, ({ switch (a) { case 1: break; default: ; } a; }))
ASK(label, ({ l: ; a; }))
ASK(assembly, ({ asm volatile(""); a; }))
ASK(handler, ({ try { a; } catch (...) { } a; }))
ASK(unevaluated, ({ int t = sizeof(call()); t + a; }))
ASK(lambda, ({ auto f = [] { return call(); }; a; }))
ASK(constant_dtor, ({ Harmless d{a}; a; }))
ASK(given, Default{a}.f)
ASK(generic, _Generic(1, int: a, default: call()))
ASK(chosen, __builtin_choose_expr(1, a, call()))

ASK(called, ({ int t = call(); t; }))
ASK(assigned, ({ int t; t = a; t; }))
ASK(condition, ({ if (int t = call()) ; a; }))
ASK(increment, ({ for (int i = a; i < 3; ++i) ; a; }))
ASK(body, ({ do call(); while (0); a; }))
ASK(in_case, ({ switch (a) { case 3: call(); } a; }))
ASK(in_handler, ({ try { a; } catch (...) { call(); } a; }))
ASK(operand, ({ asm("" : : "r"(call())); a; }))
ASK(capture, ({ auto f = [q = call()] { return q; }; a; }))
ASK(read, ({ int t = vol; a; }))
ASK(destroyed, ({ Destroyed d; a; }))
ASK(defaulted, Default{}.f)
int main() {
  printf("%d%d%d%d%d%d%d%d%d%d%d%d%d%d ", plain(3), nested(3), branch(3), loop(3),
         cases(3), label(3), assembly(3), handler(3), unevaluated(3), lambda(3),
         constant_dtor(3), given(3), generic(3), chosen(3));
  printf("%d%d%d%d%d%d%d%d%d%d%d%d ", called(3), assigned(3), condition(3),
         increment(3), body(3), in_case(3), in_handler(3), operand(3),
         capture(3), read(3), destroyed(3), defaulted(3));
  printf("%d\n", calls);
}
