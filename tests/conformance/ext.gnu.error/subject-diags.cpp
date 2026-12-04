// GNU `error` / `warning` (clang ErrorAttr, `SubjectList<[Function],
// ErrorDiag>`; WP-4308) on anything but a function: an error, for every
// spelling and for each kind of declaration a GNU attribute can
// appertain to (namespace, variable, class, union, enum, enumerator,
// typedef, alias, parameter, field, static data member, label, class and
// variable template). In a type position clang ignores it with a
// -Wignored-attributes warning.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 27:31 error "'error' attribute only applies to functions"
//@ diag: 28:32 error "'warning' attribute only applies to functions"
//@ diag: 29:16 error "'error' attribute only applies to functions"
//@ diag: 30:16 error "'warning' attribute only applies to functions"
//@ diag: 31:23 error "'error' attribute only applies to functions"
//@ diag: 32:22 error "'warning' attribute only applies to functions"
//@ diag: 33:21 error "'error' attribute only applies to functions"
//@ diag: 33:55 error "'error' attribute only applies to functions"
//@ diag: 34:30 error "'error' attribute only applies to functions"
//@ diag: 35:24 error "'warning' attribute only applies to functions"
//@ diag: 36:23 error "'error' attribute only applies to functions"
//@ diag: 38:24 error "'error' attribute only applies to functions"
//@ diag: 39:31 error "'warning' attribute only applies to functions"
//@ diag: 44:18 error "'error' attribute only applies to functions"
//@ diag: 46:35 warning "'error' attribute ignored when parsing type"
//@ diag: 47:42 error "'error' attribute only applies to functions"
//@ diag: 48:35 error "'warning' attribute only applies to functions"
namespace acme __attribute__((error("boom"))) { int a() { return 1; } }
namespace acme2 __attribute__((warning("w"))) {}
__attribute__((error("v"))) int v;
__attribute__((warning("v"))) int v2;
struct __attribute__((error("c"))) C {};
union __attribute__((warning("u"))) U { int i; };
enum __attribute__((error("e"))) E { X __attribute__((error("x"))) };
typedef int T __attribute__((error("t")));
using A __attribute__((warning("a"))) = int;
void p(__attribute__((error("p"))) int);
struct M {
  int f __attribute__((error("f")));
  static int s __attribute__((warning("s")));
  __attribute__((error("ok"))) int m();
};
void lbl() {
L:
  __attribute__((error("l")));
}
int k = sizeof(int __attribute__((error("ty"))));
template <class T> struct __attribute__((error("ct"))) CT {};
template <class T> __attribute__((warning("vt"))) T vt = T();
