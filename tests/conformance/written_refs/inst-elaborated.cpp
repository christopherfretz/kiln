// Per-specialization entries (spec/ast.md §18.9.1, §18.9.4, WP-3919): a
// dependent elaborated-type-specifier is covered. `struct T::Y *p` in a
// function template's body (role `type`) and `friend struct T::Y;` in a
// class template (role `elaborated`) each get a row naming `HY::Y`, keyed
// by the specialization. A template never instantiated (`Unused`)
// records nothing, and nothing is a miss.
//@ written-refs: inst-elaborated.refs
//@ std: c++20
struct HY { struct Y { int v; }; };
template <class T> int g(T) { struct T::Y *p = nullptr; return p ? p->v : 0; }
template <class T> struct F2 { friend struct T::Y; };
template <class T> struct Unused { friend struct T::Y; };
F2<HY> f2;
int a = g(HY{});
