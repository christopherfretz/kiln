// [cpp.subst]/1, [cpp.stringize]/2: `EXPECT_TRUE(LIKELY(L::x))` stringizes
// its argument as written and substitutes it expanded, so the written `L`
// is delivered through `LIKELY` and stringized raw
// (spec/pp.md "Fates", KM-1 case 13).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: nested-stringized.record
struct L { static bool x; };
bool check(bool, const char *);
#define LIKELY(x) __builtin_expect(!!(x), 1)
#define EXPECT_TRUE(c) check(c, #c)
bool t = EXPECT_TRUE(LIKELY(L::x));
