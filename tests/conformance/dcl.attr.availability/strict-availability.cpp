// The bionic header idiom (WP-4306): a function introduced at API level
// 31 behind `__availability__(android, strict, introduced=31)`, as the C
// library's headers spell it through macros. At android30 a use of it is
// an error (clang's strict `introduced`), the message naming the level and
// the environment; one introduced at 30 or earlier is fine. Variadic
// macro arguments and `__VA_OPT__` build the attribute as the headers do.
//@ expect: compile-fail
//@ args: --target=aarch64-linux-android30
//@ strict-diags
//@ diag: 20:20 error "'new_api' is unavailable: introduced in Android 31 android"
//@ diag: 15:5 note "'new_api' has been explicitly marked unavailable here"
#define AVAIL(what, ...) __attribute__((__availability__(android, what __VA_OPT__(,) __VA_ARGS__)))
#define INTRODUCED_IN(level) AVAIL(strict, introduced = level)
extern "C" {
int new_api(int) INTRODUCED_IN(31);
int old_api(int) INTRODUCED_IN(30);
int older_api(int) INTRODUCED_IN(21);
int lax_api(int) __attribute__((__availability__(android, introduced = 31)));
}
int use() { return new_api(1) + old_api(2) + older_api(3) + lax_api(4); }
