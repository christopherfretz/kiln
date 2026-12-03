// The member class's own extern template declaration suppresses its
// vtable and type_info. The definitions belong to a different TU.
namespace std { class type_info; }
template<class T> struct O {
  struct N { virtual int v() { return 2; } };
};
extern template struct O<int>::N;

void consume(O<int>::N*, const std::type_info*);
void use() {
  O<int>::N n;
  consume(&n, &typeid(O<int>::N));
}
