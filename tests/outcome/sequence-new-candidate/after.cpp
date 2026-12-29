namespace neu {
struct B {};
void f(B);
}
namespace neu {
void f(int);
void g() { f(0); }
}
namespace neu {
struct A {
  B b;
};
A h(A &a) { return a; }
}
