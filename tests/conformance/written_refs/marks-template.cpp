// Lookup-time marks of a template (spec/ast.md §18.16.1 (b), WP-3918): the
// pattern's entry is marked where the definition's lookup ran; a row per
// specialization found by argument-dependent lookup also carries the mark
// of that lookup, run at the instantiation ([temp.dep.candidate]/1,
// [temp.point]): `adl-mark=`, after `n::g` and `use`. Function bodies are
// instantiated at the end of the unit ([temp.point]/7), so the
// instantiation mark is the unit's last declaration.
//@ written-refs: marks-template.refs
//@ args: -fkiln-written-ref-marks
namespace n { struct S {}; }
void g(int);
template <class T> int h(T t) { g(0); g(t); return t + t; }
namespace n {
void g(S);
int operator+(S, S);
}
int use = h(n::S{});
