module;
#define TYPE char
#define VALUE 1
#define NAME get_a
#define PICK One
#include "td-own.inc"
export module td_own;
export int from_module() {
  return helper(0) == 1 && calls_helper() == 11 && get_a() == 1 && pick('a') == 1 &&
                 width('a') == 1 && calls_local() == 11 && td::calls_inner() == 2
             ? 1
             : 0;
}
