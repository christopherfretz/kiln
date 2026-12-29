union Word { int i; int j; };
struct Holder { Word w; };
consteval Holder make() { return {{.j = 1}}; }
Holder use() { return make(); }
