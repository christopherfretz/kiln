// [dcl.attr.grammar]/4 (GNU extension), [lex.string.uneval]: an attribute
// argument clang parses as an unevaluated string literal may be written in
// parentheses, any number of them (clang
// `ParseUnevaluatedStringInAttribute`), as glibc's fortify headers do
// (`__diagnose_if__(c, (msg), "warning")` with `msg` a macro), and may be
// adjacent literals or come from a macro (spec/parse.md §6.2
// "String-literal arguments", WP-3844). Verified against clang 19 and 22.
//@ strict-diags
#define MSG "message"
#define KIND "warning"
#define WARN(c, m) __attribute__((__diagnose_if__((c), (m), KIND)))

void f1(int n) __attribute__((__diagnose_if__((n > 4), (MSG), "warning")));
void f2(int n) __attribute__((diagnose_if(n < 0, ("neg" "ative"), ("error"))));
void f3(int n) __attribute__((diagnose_if(n < 0, ((("deep"))), (((KIND))))));
void f4(int n) WARN(n > 9, "via macro");
void f5(int n) __attribute__((enable_if(n >= 0, ("non-negative"))));
void f6() __attribute__((section((".text.f6"))));
void f7() __attribute__((deprecated(("old"), ("f6"))));
void f8() __attribute__((unavailable(("gone"))));
[[deprecated(("old"))]] void f9();
[[nodiscard(("use it"))]] int f10();
__attribute__((warn_unused_result(("use it")))) int f11();
[[gnu::visibility(("default"))]] void f12();
struct __attribute__((type_visibility(("default")))) S13 {};
void f14() __attribute__((annotate(("note"), 1)));
void f15() __attribute__((abi_tag(("t1"), "t2")));
void f16() __attribute__((no_sanitize(("address"), ("undefined"))));
void f17() __attribute__((no_builtin(("memcpy")))) {}
void f18() __attribute__((target(("default"))));
thread_local int v19 __attribute__((tls_model(("initial-exec"))));
extern "C" void f20() {}
extern "C" void f21() __attribute__((alias(("f20"))));
static void f22() __attribute__((weakref(("f20"))));

int main() {
  f1(1);
  f2(1);
  f3(1);
  f4(1);
  f5(1);
  (void)f10();
  (void)f11();
  f14();
  f15();
  f16();
  f17();
  f18();
  f21();
  f22();
  return v19;
}
