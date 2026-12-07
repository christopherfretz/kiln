// `ColdExprData::conv_written_type` carried through a module declaration image
// (`-fkiln-bmi-image`, `COLD_CONV_WRITTEN`, WP-4704): SFINAE through `void_t`
// in a conversion-function-id's target type on a non-dependent class survives
// BMI round-trip and prints `1 2 1 2`, matching clang.
//@ module: conv_written_mod=Inputs/conv-written-type.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 1 2
import conv_written_mod;
extern "C" int printf(const char*, ...);

struct Good { using conv = int; };
struct Bad {};

int main() {
  Fixed f;
  printf("%d %d %d %d\n",
         HasMem<Good>::v,
         HasMem<Bad>::v,
         call_probe<Good>(f, 0),
         call_probe<Bad>(f, 0));
}
