// [over.ics.list]/10 with [dcl.init.ref]/4: `void()` is reference-related to `void() noexcept`
// (the types differ in the exception specification only), so `{*fp0}` binds the rvalue reference
// to a function directly, an identity conversion. Compared as similar types they are not
// related, and the overload with the pointer was chosen (WP-6583).
//@ expect: run
//@ std: c++20
//@ stdout: 1 1
extern "C" int printf(const char *, ...);
void fn0() noexcept {}
void (*fp0)() noexcept = fn0;
int k(void (&&)()) { return 1; }
int k(void (*)()) { return 2; }
template <class> int t() { return k({*fp0}); }
int main() { printf("%d %d\n", k({*fp0}), t<int>()); }
