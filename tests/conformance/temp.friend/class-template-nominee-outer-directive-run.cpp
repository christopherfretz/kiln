//@ std: c++20
//@ expect: run
//@ exit: 3
namespace outer {
  namespace legacy {
    namespace impl {
      template<class T> struct X {
        static constexpr int peek(auto t) { return requires { t.p; } ? 1 : 3; }
      };
    }
  }
  using namespace legacy::impl;
  namespace legacy {
    struct C { template<class T> friend class X; private: int p = 1; };
  }
}
int main() { return outer::legacy::impl::X<int>::peek(outer::legacy::C{}); }
