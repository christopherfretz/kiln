// [class.pre]/3 and [basic.scope.scope]/7 (WP-4555): the original target
// is nominable when it belongs to the qualifier's inline namespace set.
//@ std: c++17
//@ expect: compile-ok

namespace N {
  inline namespace V {
    inline namespace W {
      struct S;
      template<class> struct Primary;
    }
  }
  using V::W::S;
  using V::W::Primary;
  namespace Other {
    struct S { static constexpr int origin = 3; };
    template<class> struct Primary { static constexpr int origin = 4; };
  }
  using namespace Other;
}
struct N::S { static constexpr int origin = 1; };
template<class T> struct N::Primary { static constexpr int origin = 2; };
static_assert(N::V::W::S::origin == 1 && N::S::origin == 1);
static_assert(N::V::W::Primary<int>::origin == 2 && N::Primary<int>::origin == 2);
static_assert(N::Other::S::origin == 3 && N::Other::Primary<int>::origin == 4);


namespace States {
  inline namespace Current { enum class State : int; }
  using Current::State;
}
enum class States::State : int { accepted };
static_assert(States::State::accepted == States::Current::State::accepted);
