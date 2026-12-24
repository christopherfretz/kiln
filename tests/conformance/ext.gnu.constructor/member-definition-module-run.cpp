// `constructor` on a member function's definition in a module interface,
// instantiated in the importer (WP-4505); under `--bmi-image` it comes from the
// declaration image.
//@ expect: run
//@ std: c++20
//@ module: m=Inputs/member-definition.cppm
//@ stdout: b1 f1 f4 main
import m;
extern "C" int printf(const char*, ...);
void (*volatile p)() = &K<int>::f;
template struct K<char>;
int main() { printf("main\n"); }
