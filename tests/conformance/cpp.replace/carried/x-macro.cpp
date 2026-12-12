// An X-macro table: the table's parameter is `invoked` per use, each
// entry's name `delivered`, `stringized` or `pasted`
// (spec/pp.md "Carried fates", KM-4).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: x-macro.record
#define COLORS(X) X(red) X(green)
#define ENUM(n) n,
#define NAME(n) #n,
#define GET(n) int get_ ## n();
enum Color { COLORS(ENUM) };
const char *names[] = { COLORS(NAME) };
COLORS(GET)
