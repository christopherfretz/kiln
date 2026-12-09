// [cpp.replace.general]/10, [cpp.subst]/1: the replacement-list token `L`
// of `LOG` is delivered once per expansion, the third through the
// argument of `W` (spec/pp.md "Fates", KM-1 case 8).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: body-per-expansion.record
struct L { static void log(int); };
#define LOG(m) L::log(m)
#define W(x) x
void f() {
  LOG(1);
  LOG(2);
  W(LOG(3));
}
