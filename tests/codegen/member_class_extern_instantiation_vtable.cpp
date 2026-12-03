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

// An enclosing extern template reaches a fresh grandchild. Completing
// the grandchild first leaves its vtable and RTTI implicit.
template<class T> struct A {
  struct N {
    struct G { virtual int v() { return 5; } };
  };
};
static_assert(sizeof(A<long>::N::G) > 0);
extern template struct A<int>;
extern template struct A<long>;

void consume(A<int>::N::G*, const std::type_info*);
void consume(A<long>::N::G*, const std::type_info*);
void use_grandchildren() {
  A<int>::N::G fresh;
  A<long>::N::G completed;
  consume(&fresh, &typeid(A<int>::N::G));
  consume(&completed, &typeid(A<long>::N::G));
}
