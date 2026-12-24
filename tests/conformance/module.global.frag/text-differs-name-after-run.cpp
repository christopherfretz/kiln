// [module.global.frag]/1, spec/modules.md §6 (WP-5893): a header whose
// declarations are named by macros in a module and in its importer after the
// import. Another name declares another entity.
//@ expect: run
//@ std: c++20
//@ module: td_name=Inputs/td-name.cppm
//@ stdout: 22 11
import td_name;
#define NAME get_b
#define TAG tag_b
#define VALUE 2
#include "Inputs/td-name.inc"
extern "C" int printf(const char *, ...);

int main() { printf("%d %d\n", get_b() * 10 + (int)sizeof(tag_b), from_module()); }
