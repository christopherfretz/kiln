// A block-scope using-declaration of a class template that the object's class finds as an injected-class-name.
namespace P { template <class T> struct TB { int m() { return 1; } }; }
namespace O { template <class T> struct TB { int m() { return 2; } }; }
struct K : P::TB<int> {
  int c() { using P::TB; return this->TB<int>::m(); }
  int d() { using O::TB; return this->TB<int>::m(); }
};
template <class T> struct A {};
template <class T> struct E : A<T>, P::TB<int> {
  int c() { using P::TB; return this->TB<int>::m(); }
};
int main() { K k; E<int> e; return k.c() == 1 && k.d() == 1 && e.c() == 1 ? 0 : 1; }
