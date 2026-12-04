// [basic.start.dynamic], Itanium ABI §3.2.6 (WP-4239):
// in a named module unit, inherited `init_priority` on variable templates (5)
// and inline variables (4) places them inside _ZGIW ahead of ordered
// initializers (1, 6); in the importer their priority-200 chunk calls _ZGIW
// before the priority-65535 comdat inline-variable (2) and variable-template
// (3) entries and the importer's ordered initializer (10), with __cxa_atexit
// destruction in exact reverse order (matching both clang 19 and clang 22).
//@ expect: run
//@ std: c++20
//@ module: mod_init_abi=Inputs/mod-init-order-abi.cppm
//@ stdout: +4 +5 +1 +6 +2 +3 +10 main(69) -10 -3 -2 -6 -1 -5 -4
import mod_init_abi;

extern "C" int printf(const char *, ...);

Tracker main_ord(10);

int main() {
  int total = mod_sum() + main_ord.id;
  printf("main(%d) ", total);
  return 0;
}
