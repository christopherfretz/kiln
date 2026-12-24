// kiln++ -std=c++20 --precompile a.cppm -o a.pcm; kiln++ -std=c++20 -fmodule-file=M=a.pcm -S -emit-llvm both2.cpp -o -
// Both declarations come from ONE header at ONE position, with another macro value in each. With two files kiln is right.
// clang 22 / 19 call the overload that requires C2; kiln (levels 22 and 19, with and without -fkiln-bmi-image) calls the one that requires C1.
import M;
#include "pre.h"
#define PICK C2
#include "reqclause.i.h"
int u = f(Y());
