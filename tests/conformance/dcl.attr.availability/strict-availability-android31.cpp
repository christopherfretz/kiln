// The bionic idiom of strict-availability.cpp at android31 (WP-4306):
// every function is introduced, so the unit compiles.
//@ expect: compile-ok
//@ args: --target=aarch64-linux-android31
//@ strict-diags
#define AVAIL(what, ...) __attribute__((__availability__(android, what __VA_OPT__(,) __VA_ARGS__)))
#define INTRODUCED_IN(level) AVAIL(strict, introduced = level)
extern "C" {
int new_api(int) INTRODUCED_IN(31);
int old_api(int) INTRODUCED_IN(30);
int older_api(int) INTRODUCED_IN(21);
int lax_api(int) __attribute__((__availability__(android, introduced = 31)));
}
int use() { return new_api(1) + old_api(2) + older_api(3) + lax_api(4); }
