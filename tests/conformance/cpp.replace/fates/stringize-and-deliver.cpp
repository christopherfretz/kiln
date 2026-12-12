// [cpp.subst]/1, [cpp.stringize]/2: `CHECK(L::ok(x))` uses its parameter
// once plainly and once under `#`, so the written `L` is delivered once
// and stringized once (spec/pp.md "Fates", KM-1 case 1).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: stringize-and-deliver.record
struct L { static bool ok(int); };
int fail(const char *);
#define CHECK(c) ((c) ? 0 : fail(#c))
int f(int x) { return CHECK(L::ok(x)); }
