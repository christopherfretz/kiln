// Written-reference holders (spec/ast.md §18.3, WP-4880, WP-4983, WP-5011):
// a matched explicit instantiation of a function or variable holds its own
// names (in=outer::lib::measure<double>); only one that matches nothing falls
// back to the lexically enclosing context. Pinned at namespace scope, in braced
// and braceless extern "C++" blocks and in an export block (all matched here).
//@ std: c++20
//@ written-refs: enclosing-explicit-inst.refs
export module m;

namespace outer {
namespace lib {
template <class T> int measure(T) { return 0; }
template <class T> int width = 4;
} // namespace lib

template int lib::measure<double>(double);
template int lib::width<double>;
} // namespace outer

struct P {};

template int outer::lib::measure<int>(int);
template int outer::lib::width<int>;

extern "C++" {
template int outer::lib::measure<long>(long);
template int outer::lib::width<P>;
}

extern "C++" template int outer::lib::measure<short>(short);

export {
template int outer::lib::measure<char>(char);
template int outer::lib::width<char>;
}
