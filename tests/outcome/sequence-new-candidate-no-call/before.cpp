namespace old {
struct B {};
void f(B);
}
namespace neu {
void f(int);
void g() {}
}
namespace old {
struct A {
  B b;
};
A h(A &a) { return a; }
}
