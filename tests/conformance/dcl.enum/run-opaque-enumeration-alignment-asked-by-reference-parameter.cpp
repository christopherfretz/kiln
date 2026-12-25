// [EXT] A parameter of type `E &` in a function emitted before the definition
// of `E` (spec/sema.md §4.2): it does not ask for the
// alignment, so an `alignof` evaluated later has the definition's. clang 19 differs.
//@ std: c++20
//@ requires: clang>=22
//@ expect: run
//@ stdout: reference 8
extern "C" int printf(const char *, ...);
enum E : char;
unsigned long ofE(unsigned long n = alignof(E)) { return n; }
void f(E &) {}
enum __attribute__((aligned(8))) E : char { A };
int main() { printf("reference %d\n", (int)ofE()); }
