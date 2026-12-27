// Limit of the candidate set (spec/ast.md §18.13.11 "Limits", WP-6193): a
// class derived from the closure type of a lambda that stands before an
// `auto` parameter. g++ 13, 14 and 16.1 and clang 19 and 22 search `acme`
// and find `acme::touch`; kiln does not, and the row has no mark. The golden
// is written by hand: it is the dump with the mark the row should have
// (`--update` would remove it).
//@ std: c++20
//@ written-refs: call-candidates-limit-closure-base.refs
//@ xfail(kiln): WP-6193 the set has no `incomplete:unsearched`
extern "C" [[gnu::weak]] int probe();
template <class T> struct K { friend int probe() { return 1; } };
int touch(...);
namespace acme {
int touch(const K<int> &, ...);
auto bf(decltype([] {}) f, auto) { return f; }
}
struct D : decltype(acme::bf({}, 1)) {};
constexpr int x = sizeof(touch(D{}));
int main() { int (*volatile p)() = probe; return p ? 50 : 7; }
