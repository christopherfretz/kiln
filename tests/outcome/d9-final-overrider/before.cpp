using Arg = long;
namespace app { using Arg = int; }
namespace old {
struct Base { virtual int id(long) { return 0; } };
struct Derived : Base { int id(Arg) { return 1; } };
int call(Base& b) { return b.id(0L); }
int run() { Derived d; return call(d); }
}
