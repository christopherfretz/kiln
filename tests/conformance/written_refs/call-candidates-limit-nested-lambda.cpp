// Limit of the candidate set (spec/ast.md §18.13.11 "Limits", WP-6193): the
// closure type of a lambda inside the lambda of an alias template. g++ 13,
// 14 and 16.1 search `acme` and find `acme::touch`; clang 19 and 22 and kiln
// do not, and the row has no mark. The golden is written by hand: it is the
// dump with the mark the row should have (`--update` would remove it).
//@ std: c++20
//@ written-refs: call-candidates-limit-nested-lambda.refs
//@ xfail(kiln): WP-6193 the set has no `incomplete:unsearched`
extern "C" [[gnu::weak]] int probe();
template <class T> struct K { friend int probe() { return 1; } };
int touch(...);
namespace acme {
int touch(const K<int> &, ...);
template <class T> using LL = decltype([] { return [] {}; });
}
constexpr int x = sizeof(touch(acme::LL<int>{}()));
int main() { int (*volatile p)() = probe; return p ? 50 : 7; }
