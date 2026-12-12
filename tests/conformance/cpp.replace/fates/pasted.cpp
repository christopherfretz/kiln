// [cpp.concat]/2,3: `INIT(L)` joins `L` with `_init`: pasted; `CAT(L, )`
// pastes with a placemarker, which joins nothing: `L` is delivered
// (spec/pp.md "Fates", KM-1 case 5).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: pasted.record
void L_init();
int L;
#define INIT(ns) ns##_init()
#define CAT(a, b) a##b
void f() { INIT(L); }
int y = CAT(L, );
