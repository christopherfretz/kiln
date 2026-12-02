// The directive contributes its nominee in outer, past legacy's friend lookup.
// Clang instead follows the nominee into legacy. Follow [namespace.udir]/2 and
// [basic.link] as GCC does.
//@ skip(clang): clang looks past the innermost namespace at an outer directive
//@ oracle: gcc
//@ std: c++20
//@ expect: run
//@ exit: 3
namespace outer {
  namespace legacy {
    namespace impl {
      struct X {
        static constexpr int peek(auto t) { return requires { t.p; } ? 1 : 3; }
      };
    }
  }
  using namespace legacy::impl;
  namespace legacy {
    struct C { friend class X; private: int p = 1; };
  }
}

namespace Elsewhere {
  struct X {
    static constexpr int peek(auto t) { return requires { t.p; } ? 1 : 3; }
  };
}
namespace Global { namespace In { using Elsewhere::X; } }
using namespace Global::In;
namespace Global {
  struct C { friend class X; private: int p = 1; };
}
static_assert(Elsewhere::X::peek(Global::C{}) == 3);

constexpr int local() {
  using namespace Elsewhere;
  struct C { friend class X; private: int p = 1; };
  return Elsewhere::X::peek(C{});
}
static_assert(local() == 3);

int main() { return outer::legacy::impl::X::peek(outer::legacy::C{}); }
