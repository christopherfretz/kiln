// kiln++ -std=c++20 -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs
// Main 391fc8439 and WP-5661 merged with WP-5792 (4ea67110f): the entry of 'm' in C::t has "def=0" and no "+base",
// so its found set is empty and closed, but both specializations select legacy::B::m.
// clang 22 / 19 and g++ 14 / 16.1 select legacy::B::m in both too, so the program's meaning is right; only the set is wrong.
namespace legacy { struct B { int m() { return 1; } }; }
struct D : legacy::B {};
struct H { struct legacy { struct B { int m() { return 2; } }; }; };
struct E : legacy::B, H, H::legacy::B {};
template <class T> struct C : T { int t() { return this->legacy::B::m(); } };
int u = C<D>{}.t() + C<E>{}.t();
