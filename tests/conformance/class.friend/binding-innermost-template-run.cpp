// An unqualified friend template searches the innermost namespace.
//@ std: c++20
//@ expect: run
//@ exit: 3
namespace acme { template <class U> constexpr int h(U u) { if constexpr (requires { u.p; }) return 1; else return 3; } }
namespace legacy { struct C { template <class U> friend constexpr int h(U); private: int p = 1; }; }
int main() { return acme::h(legacy::C{}); }
