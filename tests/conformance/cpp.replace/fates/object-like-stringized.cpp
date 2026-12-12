// [cpp.stringize]/2, [cpp.subst]/1: `XSTR(NAME)` expands `NAME` in the
// argument and `STR` stringizes the result, so the body token `L` of that
// expansion is stringized; `NAME()` delivers it
// (spec/pp.md "Fates", KM-1 case 9).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: object-like-stringized.record
struct L { static void f(); };
#define NAME ::L::f
#define STR(x) #x
#define XSTR(x) STR(x)
void g() {
  const char *s = XSTR(NAME);
  NAME();
}
