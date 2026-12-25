// [class.temporary]/6, [except.ctor]/2: an operand evaluated after a
// nested aggregate (a later element, an index) throws: the temporary the
// nested aggregate extends is destroyed. clang deactivates its EH cleanup at
// the end of the nested aggregate and leaks it, so its IR has fewer landing
// pads (spec/codegen.md, docs/status/deviations.md). With nothing evaluated
// afterwards, and for the elements of an array, the IR is clang's:
// eh_lifetime_extended.cpp.
struct T { T(int); ~T(); int v() const; };
int g(int);
struct A { const T& t; int x; };
struct N { A a; int y; };
void n1() { N n{{T(1), 2}, g(1)}; g(n.y); }
struct S { A a; int arr[2]; };
void i1() { const int& r = S{{T(1), 2}, {3, 4}}.arr[g(1)]; g(r); }
