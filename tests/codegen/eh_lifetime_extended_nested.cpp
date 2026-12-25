// [class.temporary]/6, [except.ctor]/2: an operand evaluated after a
// nested aggregate (a later element, an index) throws: the temporary the
// nested aggregate extends is destroyed. clang deactivates its EH cleanup at
// the end of the nested aggregate and leaks it, so its IR has fewer landing
// pads (spec/codegen.md, docs/status/deviations.md). With nothing evaluated
// afterwards the IR is clang's: eh_lifetime_extended.cpp.
struct T { T(int); ~T(); int v() const; };
int g(int);
struct A { const T& t; int x; };
void h1() { A arr[2] = {{T(1), g(1)}, {T(2), g(2)}}; g(arr[0].x); }
void h2(int c) { A arr[2] = {{c ? T(1) : T(2), g(1)}, {T(2), g(2)}}; g(arr[1].x); }
struct N { A a; int y; };
void n1() { N n{{T(1), 2}, g(1)}; g(n.y); }
struct S { A a; int arr[2]; };
void i1() { const int& r = S{{T(1), 2}, {3, 4}}.arr[g(1)]; g(r); }
