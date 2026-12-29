namespace old {
struct B {};
void f(B);
}
namespace neu {
void f(int);
void g() { f(0); }
}
namespace old {
B h(B &a) { return a; }
}
