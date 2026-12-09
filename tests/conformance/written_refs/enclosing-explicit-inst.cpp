// The written-reference table (spec/ast.md §18.3, WP-4880, WP-4983):
// an explicit instantiation of a function or variable declares nothing;
// its names are held by the lexically enclosing context around it
// (the translation unit, a namespace, a linkage-specification or an
// export block), never the context its qualifier enters.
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
