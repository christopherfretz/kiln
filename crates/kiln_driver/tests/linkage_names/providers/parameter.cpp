namespace legacy {
struct A { int v; };
template<A a> int f() { return *&a.v; }
int use() { return f<A{3}>(); }
}
