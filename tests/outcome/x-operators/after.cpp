struct Key { int v; bool operator==(const Key&) const = default; };
struct Mark { int v; bool operator==(Mark) const; bool operator!=(Mark) const; };
void add(char& c, int v) { c += (long)v; }
int pick(bool b) { return b ? 2 : 1; }
bool unequal(Key a, Key b) { return !(a != b); }
bool marked(Mark a, Mark b) { return a != b; }
int common(int a) { return a ?: 4; }
int same(int a) { a -= 1; return a ? a : 2; }
