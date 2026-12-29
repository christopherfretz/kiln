//@ std: c++20
//@ written-refs: call-candidates-limit-parameter-closure-base.refs
//@ xfail(kiln): WP-6879 the set has no `incomplete:unsearched`
namespace al { template<class T> using L = decltype([](decltype([]{}) x) { return x; }({})); }
namespace user { using C = al::L<int>; }
namespace al { template<class U> char g(U) { return 0; } }
int g(...) { return 1; }
struct D : user::C {};
int main() { return g(D{}); }
