// A prior implicit definition keeps the vtable implicit even when a
// later explicit instantiation defines the member functions.
namespace std { class type_info; }
template<class T> struct O {
  struct A { virtual int v() { return 1; } };
};

int early() { O<long>::A a; return a.v(); }
template struct O<long>::A;

// The preceding extern template supplied the class definition and made
// its vtable external. The definition here instantiates its members.
extern template struct O<int>::A;
template struct O<int>::A;

void consume(O<long>::A*, const std::type_info*);
void consume(O<int>::A*, const std::type_info*);
void late() {
  O<long>::A used;
  O<int>::A declared;
  consume(&used, &typeid(O<long>::A));
  consume(&declared, &typeid(O<int>::A));
}
