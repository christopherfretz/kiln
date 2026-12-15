// Rule T (spec/ast.md §18.14.11): type facts read through declarations.
// Rule T's parser test checks the key verdicts at both compat levels, in
// both size worlds and in the twin with a fully keyed selection.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: type-fixing-declarations.refs
// The partial selection of Pick<false, short, long> is intentionally unrecorded.

#ifndef NARROW
#define NARROW int
#endif
template<class T> struct Guard { Guard() noexcept(sizeof(T) == sizeof(NARROW)); };
template<bool, class True, class False> struct Pick { using type = True; };
template<class True, class False> struct Pick<false, True, False> { using type = False; };
template<int Value> struct Result { static constexpr int value = Value; };

using Selected = Pick<noexcept(Guard<long>()), short, long>::type;
typedef Selected Typedef;
typedef Selected Array[2];
struct Member { typedef Selected Type; };
template<class> struct Pattern { using Type = Selected; };
template<class> using Alias = Selected;
namespace Imported { using Type = Selected; }
using Imported::Type;

enum Kind : Selected { first = 1 };
enum Copy : __underlying_type(Kind) { copied = first };
struct Layout { char prefix; Array values; };
constexpr auto promoted() { return +first; }
constexpr int block_type_size() { typedef Selected Local; return sizeof(Local); }

struct alignas(Selected) Aligned { char c; };
constexpr int default_size(int n = sizeof(Selected)) { return n; }
struct Init { int size = sizeof(Selected); };
constexpr int saved_size = sizeof(Selected);
enum Width { width = sizeof(Selected) };

// Consumer starts here.
template<class T> using Size = Result<int(sizeof(Typedef)) + 0 * sizeof(T)>;
template<class T> using Align = Result<int(alignof(Layout)) + 0 * sizeof(T)>;
template<class T> using MemberSize = Result<int(sizeof(Member::Type)) + 0 * sizeof(T)>;
template<class T> using PatternSize = Result<int(sizeof(typename Pattern<int>::Type)) + 0 * sizeof(T)>;
template<class T> using AliasSize = Result<int(sizeof(Alias<int>)) + 0 * sizeof(T)>;
template<class T> using ImportedSize = Result<int(sizeof(Type)) + 0 * sizeof(T)>;
template<class T> using Promotion = Result<int(sizeof(+first)) + 0 * sizeof(T)>;
template<class T> using Underlying = Result<int(sizeof(Copy)) + 0 * sizeof(T)>;
template<class T> using Deduced = Result<int(sizeof(promoted())) + 0 * sizeof(T)>;
template<class T> using Block = Result<block_type_size() + 0 * sizeof(T)>;
template<class T> using Attribute = Result<int(alignof(Aligned)) + 0 * sizeof(T)>;
template<class T> using DefaultArg = Result<default_size() + 0 * sizeof(T)>;
template<class T> using Nsdmi = Result<Init{}.size + 0 * sizeof(T)>;
template<class T> using Variable = Result<saved_size + 0 * sizeof(T)>;
template<class T> using Enumerator = Result<width + 0 * sizeof(T)>;
template<class T> using Clean = Result<int(sizeof(T))>;

using check_size = Size<int>;
using check_align = Align<int>;
using check_member = MemberSize<int>;
using check_pattern = PatternSize<int>;
using check_alias = AliasSize<int>;
using check_imported = ImportedSize<int>;
using check_promotion = Promotion<int>;
using check_underlying = Underlying<int>;
using check_deduced = Deduced<int>;
using check_block = Block<int>;
using check_clean = Clean<int>;

struct Later;
template<class T> using LaterSize = Result<int(sizeof(T))>;
struct Later { Array values; };
using check_later = LaterSize<Later>;

struct Temporary { ~Temporary() {} };
template<class T> Temporary make_temporary(T) { return {}; }
void discard_temporary() { make_temporary(1); }

constexpr int selected_size = sizeof(long) == sizeof(NARROW) ? sizeof(short) : sizeof(long);
constexpr int promoted_size = sizeof(long) == sizeof(NARROW) ? sizeof(int) : sizeof(long);
static_assert(check_size::value == selected_size);
static_assert(check_align::value == selected_size);
static_assert(check_member::value == selected_size);
static_assert(check_pattern::value == selected_size);
static_assert(check_alias::value == selected_size);
static_assert(check_imported::value == selected_size);
static_assert(check_promotion::value == promoted_size);
static_assert(check_underlying::value == selected_size);
static_assert(check_deduced::value == promoted_size);
static_assert(check_block::value == selected_size);
static_assert(check_later::value == 2 * selected_size);
static_assert(Attribute<int>::value == selected_size);
static_assert(DefaultArg<int>::value == selected_size);
static_assert(Nsdmi<int>::value == selected_size);
static_assert(Variable<int>::value == selected_size);
static_assert(Enumerator<int>::value == selected_size);
static_assert(check_clean::value == sizeof(int));

template<class T> constexpr bool same(T x, T y) { return x == y; }
template<class T> constexpr int count(T x) {
  int i = 0;
  while (!same(x, T{})) {
    --x;
    ++i;
  }
  return i;
}
constexpr int wrapped() { return count<int>(3); }
template<class T> using Wrapped = Result<wrapped() + 0 * sizeof(T)>;
static_assert(Wrapped<int>::value == 3);

template<int Count> struct Extent;
template<int N> struct Extent {
  constexpr int size() const { return N; }
};
template<class T> using ColdBody = Result<Extent<3>{}.size() + 0 * sizeof(T)>;
static_assert(ColdBody<int>::value == 3);
static_assert(Extent<4>{}.size() == 4);
template<class T> using WarmBody = Result<Extent<4>{}.size() + 0 * sizeof(T)>;
static_assert(WarmBody<int>::value == 4);
