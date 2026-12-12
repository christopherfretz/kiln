// [cpp.subst]/1: an argument whose parameter is not used, and the operand
// of an assert-shaped macro under NDEBUG, are dropped
// (spec/pp.md "Fates", KM-1 case 4).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: dropped.record
#define NDEBUG 1
#ifdef NDEBUG
#define assert(e) ((void)0)
#else
#define assert(e) ((e) ? (void)0 : abort())
#endif
#define EAT(x)
struct L { static int v; };
void f() { EAT(L::v); assert(L::v == 1); }
