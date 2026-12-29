namespace neu {
struct B {};
void f(B);
}
namespace neu {
void f(int);
void g() { f(0); }
}
namespace neu {
B h(B &a) { return a; }
}
