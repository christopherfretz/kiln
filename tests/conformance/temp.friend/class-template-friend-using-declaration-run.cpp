//@ std: c++20
//@ expect: run
//@ exit: 1
namespace legacy {
namespace impl {
  template<class T> struct X {
    static constexpr int peek(auto t) { return requires { t.p; } ? 1 : 3; }
  };
}
using impl::X;
struct C { template<class T> friend class X; private: int p = 1; };

using namespace impl;
struct J { template<class T> friend class X; private: int p = 1; };
template<class U> struct S { template<class T> friend class X; private: U p = 1; };
template struct S<int>;
}
static_assert(legacy::impl::X<int>::peek(legacy::C{}) == 1);
static_assert(legacy::impl::X<int>::peek(legacy::J{}) == 1);
int main() { return legacy::impl::X<int>::peek(legacy::S<int>{}); }
