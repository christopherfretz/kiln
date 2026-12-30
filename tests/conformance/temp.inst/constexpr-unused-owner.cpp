// [temp.inst]/5, [dcl.fct.default]: neither use of nullptr needs a
// destructor body in this unit. Reduced from public code.
//@ expect: compile-ok
//@ std: c++23
//@ args: -std=gnu++23
//@ skip(clang): clang 19 and 22 instantiate the deleter in these defaults
//@ skip(gcc): g++ 13 and 14 diagnose the member initializer
#include <memory>
class Builder;
void declare_only(std::unique_ptr<Builder> b = nullptr);
struct H { std::unique_ptr<Builder> p = nullptr; H(); ~H(); };
