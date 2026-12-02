// Lookup-time marks of names looked up with their scope walk's
// provenance (spec/ast.md §18.17.1, §18.7.1): a user-defined literal's
// literal operator ([lex.ext]/2), a named operator-function-id call
// ([over.oper]/2) and a template-id's template name, unqualified and
// qualified. Each row has a mark at its own lookup, none `mark=none`.
//@ written-refs: marks-oper-names.refs
//@ args: -fkiln-written-ref-marks
struct V { int x; };
bool operator==(V, V);
int operator""_k(unsigned long long);
template <class T> int t(T) { return 1; }
namespace n {
struct W { int y; };
bool operator==(W, W);
int operator""_m(unsigned long long);
template <class T> int u(T) { return 2; }
}
int f(V a) { return operator==(a, a) + 1_k + t<int>(0); }
int g(n::W b) {
  using n::operator""_m;
  return n::operator==(b, b) + ::operator==(V{1}, V{1}) + 2_m + n::u<long>(0) +
         ::t<char>('c');
}
