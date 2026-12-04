// GNU `error` / `warning` (clang ErrorAttr; WP-4308): the function gets
// "dontcall-error" / "dontcall-warn" with the message on its declaration
// and its definition, and each call of it `!srcloc` (the back end reports
// a call that survives to code generation, not the frontend). A
// redeclaration inherits the first declaration's message; a member, a
// template and its specializations, an inline function never called, a
// call in an unevaluated operand or a discarded `if constexpr` branch.
__attribute__((error("boom"))) int a();
__attribute__((warning("careful"))) int w();
[[gnu::error("scoped")]] int g();
__attribute__((error("first"))) int r();
int r();
struct S {
  __attribute__((error("member"))) int m();
  __attribute__((warning("static member"))) static int sm();
};
template <class T> __attribute__((error("template"))) T t(T);
__attribute__((error("never called"))) inline int inl() { return 1; }
__attribute__((error("discarded"))) int unc();
__attribute__((error("defined"))) int def() { return 2; }
__attribute__((warning("with \"quotes\""))) int q();
int u1() { return a() + w() + g() + r() + q(); }
int u2(S s) { return s.m() + S::sm(); }
int u3() { return t(1); }
int u4() { return sizeof(a()); }
template <bool B> int u5() {
  if constexpr (B)
    return unc();
  else
    return 0;
}
int u6() { return u5<false>(); }
int u7() { return def(); }
int (*fp)() = &a;
int u8() { return fp(); }
