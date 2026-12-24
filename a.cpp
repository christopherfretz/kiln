// [basic.lookup.qual], [class.member.lookup]: the object's class is completed (instantiated)
// before `eh` is looked up in it. Valid; 7 is right.
struct E { int m; };
template <class T> struct D : E { using eh = E; };
template <class T> int f(T &x) { return x.eh::m; }
template int f<D<int> >(D<int> &);
int main() { D<int> d; d.m = 7; return f(d); }
