// WP-4598, [class.pre]/3 and [dcl.enum]/4.
//@ expect: compile-ok
//@ std: c++20

namespace Direct {
  struct S;
  enum class E : int;
  struct Host {
  private:
    static constexpr int secret = 1;
    friend struct Friend;
  };
  struct Friend;
  namespace Other { struct S {}; enum class E : int { other }; }
  using namespace Other;
}
struct Direct::S { static constexpr int value = 1; };
struct Direct::Friend { static constexpr int value = Host::secret; };
enum class Direct::E : int { accepted };
static_assert(Direct::S::value == 1 && Direct::Friend::value == 1);
static_assert(Direct::E::accepted == Direct::E{});

namespace Inline {
  inline namespace Current {
    inline namespace Nested { struct S; enum class E : int; }
  }
  namespace Other { struct S {}; enum class E : int { other }; }
  using namespace Other;
}
struct Inline::S { static constexpr int value = 2; };
enum class Inline::E : int { accepted };
static_assert(Inline::S::value == 2 && Inline::Current::Nested::S::value == 2);
static_assert(Inline::E::accepted == Inline::Current::Nested::E::accepted);
