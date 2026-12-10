// [cpp.stringize]: `#x` is stringized (an empty argument too), and the
// copies inside `#__VA_OPT__( )` (spec/pp.md "Carried fates", KM-4).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: stringized.record
#define STR(x) #x
#define SV(...) #__VA_OPT__(__VA_ARGS__)
const char *s = STR(a  b);
const char *t = STR();
const char *u = SV(c);
