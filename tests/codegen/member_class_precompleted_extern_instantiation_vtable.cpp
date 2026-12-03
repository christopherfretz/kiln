// Completing the class before its own extern template declaration keeps
// its existing implicit vtable and RTTI.
namespace std { class type_info; }
template<class T> struct O {
  struct A { virtual int v() { return 1; } };
};

int early() { O<short>::A a; return a.v(); }
extern template struct O<short>::A;

void consume(O<short>::A*, const std::type_info*);
void late() {
  O<short>::A a;
  consume(&a, &typeid(O<short>::A));
}
