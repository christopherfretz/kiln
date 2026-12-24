// [basic.link]/3, [module.global.frag]/1, spec/modules.md §6 (WP-5893): a
// header included by a module's global module fragment and by its importer
// before the import, under macro definitions that give the same number of
// tokens. What has internal linkage, another name, other parameters or other
// constraints is another entity, and each unit uses its own.
//@ expect: run
//@ std: c++20
//@ module: td_own=Inputs/td-own.cppm
//@ stdout: 1 2 22 2 2 4 42 4
#define TYPE int
#define VALUE 2
#define NAME get_b
#define PICK Four
#include "Inputs/td-own.inc"
import td_own;
extern "C" int printf(const char *, ...);

int main() {
  printf("%d %d %d %d %d %d %d %d\n", from_module(), helper(0), calls_helper(), get_b(), pick(0),
         width(0), calls_local(), td::calls_inner());
}
