// The inner lambda is written inside the lambda of the alias template
// (spec/ast.md §18.13.11, WP-6876). The call of touch leaves the namespace
// of the alias and the outer closure class unsearched. Both places belong
// on the row behind the incomplete:unsearched mark.
//
//@ std: c++20
//@ written-refs: call-candidates-limit-nested-lambda.refs

extern "C" [[gnu::weak]] int probe();
template <class T> struct K { friend int probe() { return 1; } };
int touch(...);
namespace acme {
int touch(const K<int> &, ...);
template <class T> using LL = decltype([] { return [] {}; });
}
constexpr int x = sizeof(touch(acme::LL<int>{}()));
int main() { int (*volatile p)() = probe; return p ? 50 : 7; }
