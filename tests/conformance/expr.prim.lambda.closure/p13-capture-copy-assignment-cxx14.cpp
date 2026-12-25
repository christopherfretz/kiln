// p13-capture-copy-assignment.cpp in C++14, where a closure type without
// captures has no copy assignment operator either (WP-5832).
//@ std: c++14
//@ expect: compile-ok
//@ strict-diags
#include "p13-capture-copy-assignment.cpp"
