// [basic.start.dynamic]/5, spec/modules.md §7 (WP-4143):
// each module partition initializes its own internal-linkage variables
// exactly once inside its own `_ZGIW` initializer; neither importing
// partitions, the primary interface, nor an external importer re-runs them.
//@ expect: run
//@ std: c++20
//@ module: ivp:part=Inputs/ivp-part.cppm
//@ module: ivp:impl=Inputs/ivp-impl.cppm
//@ module: ivp=Inputs/ivp.cppm
//@ stdout: count 7
import ivp;
extern "C" int printf(const char *, ...);

int main() { printf("count %d\n", all_count()); }
