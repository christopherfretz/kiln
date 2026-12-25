// [EXT] A parameter of type `E &` in a function emitted before the definition
// of `E` (spec/sema.md §4.2): clang 19 asks for the
// alignment there, so an `alignof` evaluated later keeps the declaration's.
//@ std: c++20
//@ requires: clang<22
//@ expect: run
//@ stdout: reference 1
extern "C" int printf(const char *, ...);
enum E : char;
unsigned long ofE(unsigned long n = alignof(E)) { return n; }
void f(E &) {}
enum __attribute__((aligned(8))) E : char { A };
int main() { printf("reference %d\n", (int)ofE()); }
