// WP-4598, [class.pre]/3 and [dcl.enum]/4.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 23:11 error "no struct named 'S' in namespace 'N'"
//@ diag: 24:10 error "no class named 'C' in namespace 'N'"
//@ diag: 25:10 error "no union named 'U' in namespace 'N'"
//@ diag: 26:15 error "no enum named 'E' in namespace 'N'"
//@ diag: 27:9 error "no enum named 'F' in namespace 'N'"
//@ diag: 29:15 error "no struct named 'S' in namespace 'N'"
//@ diag: 44:18 error "no struct named 'WithBody' in namespace 'Indirect'"
//@ diag: 49:17 error "no struct named 'Hidden' in namespace 'Unnamed'"
//@ diag: 57:15 error "no struct named 'ViaInline' in namespace 'Outer'"
//@ diag: 63:12 error "forward declaration of enum cannot have a nested name specifier"
//@ diag: 63:20 error "no enum named 'State' in namespace 'Opaque'"

namespace N {
  namespace M { struct S; class C; union U; enum class E : int; enum F : unsigned; }
  using namespace M;
}
struct N::S *reference;
N::E *enum_reference;
struct N::S {};
class N::C {};
union N::U { int value; };
enum class N::E : int { rejected };
enum N::F : unsigned { rejected };
namespace Alias = N;
struct Alias::S {};

struct N::M::S { static constexpr int value = 1; };
class N::M::C { public: static constexpr int value = 2; };
union N::M::U { int value; };
enum class N::M::E : int { accepted };
enum N::M::F : unsigned { accepted_f };
static_assert(N::S::value == 1 && N::C::value == 2);
static_assert(N::E::accepted == N::M::E::accepted && N::accepted_f == N::M::accepted_f);

namespace T {
  namespace Inner { struct WithBody; }
  using namespace Inner;
}
namespace Indirect { using namespace T; }
struct Indirect::WithBody { UnknownType skipped; };
struct T::Inner::WithBody { static constexpr int value = 3; };
static_assert(Indirect::WithBody::value == 3);

namespace Unnamed { namespace { struct Hidden; } }
struct Unnamed::Hidden {};

namespace Outer {
  inline namespace Current {
    namespace Distractor { struct ViaInline; }
    using namespace Distractor;
  }
}
struct Outer::ViaInline {};

namespace Opaque {
  namespace Source { enum class State : int; }
  using namespace Source;
}
enum class Opaque::State : int;
enum class Opaque::Source::State : int { active };
static_assert(Opaque::State::active == Opaque::Source::State::active);
