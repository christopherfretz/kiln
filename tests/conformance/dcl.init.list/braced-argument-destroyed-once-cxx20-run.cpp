// `braced-argument-destroyed-once-run.cpp` in C++20, where a prvalue
// initializes its object directly ([dcl.init.general]/16.6.1).
//@ expect: run
//@ std: c++20
//@ stdout: ok 540
#include "braced-argument-destroyed-once-run.cpp"
