//@ std: c++20
//@ expect: run
namespace Outside {
  struct X {
    static constexpr int peek(auto t) { return requires { t.p; } ? 1 : 3; }
  };
}
namespace Inline {
  inline namespace In {
    struct X {
      static constexpr int peek(auto t) { return requires { t.p; } ? 1 : 3; }
    };
  }
  struct C { friend class X; private: int p = 1; };
}
namespace Chain {
  namespace In {
    namespace Deep {
      struct X {
        static constexpr int peek(auto t) { return requires { t.p; } ? 1 : 3; }
      };
    }
    using namespace Deep;
    using namespace Outside;
  }
  using namespace In;
  struct C { friend class X; private: int p = 1; };
}
namespace Decl {
  using Outside::X;
  struct C { friend class X; private: int p = 1; };
}
namespace DescendantDecl {
  namespace In { using Outside::X; }
  using namespace In;
  struct C { friend class X; private: int p = 1; };
}
namespace IgnoreOutside {
  using namespace Outside;
  struct C { friend class X; private: int p = 1; };
}
namespace IgnoreLate {
  struct C { friend class X; private: int p = 1; };
  namespace In { using Outside::X; }
  using namespace In;
}
namespace Outside {
  namespace IgnoreOuter {
    struct C { friend class X; private: int p = 1; };
  }
}
namespace ExactWins {
  namespace In {
    struct X {
      static constexpr int peek(auto t) { return requires { t.p; } ? 1 : 3; }
    };
  }
  using In::X;
  using namespace In;
  struct C { friend class X; private: int p = 1; };
}

static_assert(Inline::In::X::peek(Inline::C{}) == 1);
static_assert(Chain::In::Deep::X::peek(Chain::C{}) == 1);
static_assert(Outside::X::peek(Chain::C{}) == 3);
static_assert(Outside::X::peek(Decl::C{}) == 1);
static_assert(Outside::X::peek(DescendantDecl::C{}) == 1);
static_assert(Outside::X::peek(IgnoreOutside::C{}) == 3);
static_assert(Outside::X::peek(IgnoreLate::C{}) == 3);
static_assert(Outside::X::peek(Outside::IgnoreOuter::C{}) == 3);
static_assert(ExactWins::In::X::peek(ExactWins::C{}) == 1);
int main() {}
