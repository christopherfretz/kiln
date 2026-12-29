//@ std: c++20
//@ written-refs: call-candidates-limit-parameter-closure-argument.refs
//@ xfail(kiln): WP-6879 the set has no `incomplete:template-id`
namespace al { template<class T> using L = decltype([](decltype([]{}) x) { return x; }({})); }
namespace user { using C = al::L<int>; }
namespace al { template<class U> char g(U) { return 0; } }
int g(...) { return 1; }
namespace lib2 { template<class> void h() {} }
int main() { return g(lib2::h<user::C>); }
