// [basic.stc.static]/2 (WP-5909): a statement expression in the default member
// initializer of a local class is a side effect of an unused variable of that
// class, one that only assigns included.
//@ expect: run
//@ std: c++20
//@ args: -Wno-unused-variable -Wno-gnu-statement-expression
int n;
inline auto assigns() { struct L { int p = ({ n += 1; 7; }); }; return [] { return L{}; }; }
using Assigns = decltype(assigns()());
static Assigns a{};
inline auto calls() { struct L { int p = ({ n += 10; }); }; struct M { L l{}; }; return [] { return M{}; }; }
static decltype(calls()()) b{};
int main() { return n != 11; }
