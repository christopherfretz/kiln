//@ expect: run
//@ std: c++20
//@ module: auto_image=Inputs/var-template-auto-image.cppm
//@ args: -fkiln-bmi-image
//@ stdout: 1 1 3 7 1 | 3 5 11
//@ skip(clang): kiln-only flags
// WP-6511: a named module read through its declaration image. A reader starts after
// what it reads, instantiated by the interface or here.
import auto_image;
extern "C" int printf(const char *, ...);
int main() { printf("| %d %d %d\n", deduced(), written(), x<long>); }
