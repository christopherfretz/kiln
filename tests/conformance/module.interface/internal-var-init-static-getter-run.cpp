// [basic.start.dynamic], [basic.link], spec/modules.md §7 (WP-4165):
// for the common `static int s = bump(); export int get() { return s; }`
// shape, `s` must be initialized exactly once in the module interface unit,
// not re-initialized in importers or module implementation units. Clang 19
// and 22 re-run `s`'s dynamic initializer in the importer and in the module
// implementation unit (yielding `count 3` instead of `count 1`), so oracle
// comparison is disabled here.
//@ expect: run
//@ std: c++20
//@ oracle: none
//@ skip(clang): clang 19 and 22 re-run static dynamic initializer in importer and implementation unit
//@ module: ivsg=Inputs/ivsg.cppm
//@ unit: Inputs/ivsg-impl.cpp
//@ stdout: get 1 impl 1 count 1
import ivsg;
extern "C" int printf(const char *, ...);

int main() {
  int a = get();
  int b = impl_touch();
  int c = get_count();
  printf("get %d impl %d count %d\n", a, b, c);
  return (a == 1 && b == 1 && c == 1) ? 0 : 1;
}
